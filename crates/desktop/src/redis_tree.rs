use super::*;
#[derive(Default)]
pub(super) struct RedisPage {
    pub(super) items: Vec<ObjectItem>,
    pub(super) cursor: Option<String>,
    pub(super) error: Option<String>,
    pub(super) busy: bool,
    sequence: u64,
    pattern: String,
}

impl DatabaseView {
    pub(crate) fn redis_note_applied(
        &mut self,
        id: Uuid,
        generation: u64,
        database: &str,
        deleted: Option<&[u8]>,
        cx: &mut Context<Self>,
    ) {
        if self.note_generation(id) != generation {
            return;
        }
        if let Some(key) = deleted {
            for (scope, page) in &mut self.tree.redis_pages {
                if scope.id == id && scope.generation == generation && scope.database == database {
                    page.items
                        .retain(|item| item.key.as_deref().unwrap_or(item.name.as_bytes()) != key);
                    page.sequence = page.sequence.wrapping_add(1);
                    page.busy = false;
                }
            }
        }
        self.tree.redis_stats.remove(&id);
        self.tree.redis_stats_loading.remove(&id);
        self.tree.revision += 1;
        cx.notify();
    }

    pub(super) fn load_redis_stats(&mut self, id: Uuid, cx: &mut Context<Self>) {
        let generation = self.note_generation(id);
        if self
            .tree
            .redis_stats
            .get(&id)
            .is_some_and(|(saved, _)| *saved == generation)
            || self.tree.redis_stats_loading.contains_key(&id)
        {
            return;
        }
        let database = self
            .note_profile(id)
            .map(|p| p.database.clone())
            .unwrap_or_default();
        let receiver = self.mcp_request(
            id,
            generation,
            database,
            workbench::Action::RedisDatabaseStats,
            cx,
        );
        self.tree.redis_stats_next = self.tree.redis_stats_next.wrapping_add(1);
        let sequence = self.tree.redis_stats_next;
        self.tree.redis_stats_loading.insert(id, sequence);
        cx.spawn(async move |owner, cx| {
            let reply = receiver.recv().await;
            let _ = owner.update(cx, |this, cx| {
                if this.tree.redis_stats_loading.get(&id) != Some(&sequence) {
                    return;
                }
                this.tree.redis_stats_loading.remove(&id);
                if this.note_generation(id) != generation {
                    return;
                }
                let stats = if let Ok(Ok(Reply::RedisDatabaseStats(stats))) = reply {
                    stats
                } else {
                    this.directory_databases(id)
                        .into_iter()
                        .map(|name| (name, None, None, None))
                        .collect()
                };
                this.tree.redis_stats.insert(id, (generation, stats));
                this.tree.revision += 1;
                cx.notify();
            });
        })
        .detach();
    }
    pub(super) fn redis_database_filter_menu(
        &self,
        id: Uuid,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let owner = cx.entity().downgrade();
        let hidden = !self.tree.redis_show_empty.contains(&id);
        Button::new(SharedString::from(format!("redis-database-filter-{id}")))
            .ghost()
            .small()
            .icon(IconName::Settings2)
            .dropdown_caret(false)
            .tooltip(t(cx, "redis.databases.all"))
            .dropdown_menu(move |mut menu, _, cx| {
                for (hide, key) in [
                    (false, "redis.databases.all"),
                    (true, "redis.databases.nonempty"),
                ] {
                    let owner = owner.clone();
                    menu = menu.item(
                        PopupMenuItem::new(t(cx, key))
                            .checked(hidden == hide)
                            .on_click(move |_, _, cx| {
                                let _ = owner.update(cx, |this, cx| {
                                    if hide {
                                        this.tree.redis_show_empty.remove(&id);
                                    } else {
                                        this.tree.redis_show_empty.insert(id);
                                    }
                                    this.load_redis_stats(id, cx);
                                    this.tree.revision += 1;
                                    cx.notify();
                                });
                            }),
                    );
                }
                menu
            })
            .into_any_element()
    }
    pub(in crate::database) fn scan_redis_scope(
        &mut self,
        id: Uuid,
        database: String,
        more: bool,
        cx: &mut Context<Self>,
    ) {
        let scope = Scope {
            id,
            database,
            generation: self.note_generation(id),
        };
        if !self.tree_scope_current(&scope) {
            return;
        }
        let pattern = self
            .tree
            .redis_inputs
            .get(&scope)
            .map(|i| i.read(cx).value().trim().to_string())
            .unwrap_or_default();
        if !self.tree.redis_pages.contains_key(&scope) && self.tree.redis_pages.len() >= 32 {
            feedback::error(t(cx, "database.tree.limit"), cx);
            return;
        }
        let page = self.tree.redis_pages.entry(scope.clone()).or_default();
        if more && (page.busy || page.cursor.is_none() || page.items.len() >= 5000) {
            return;
        }
        if !more {
            page.items.clear();
            page.cursor = None;
            page.pattern = pattern;
        }
        page.sequence += 1;
        let sequence = page.sequence;
        page.busy = true;
        page.error = None;
        let action = Action::RedisScan {
            cursor: if more { page.cursor.clone() } else { None },
            pattern: page.pattern.clone(),
        };
        let receiver = self.mcp_request(id, scope.generation, scope.database.clone(), action, cx);
        self.tree.revision += 1;
        cx.notify();
        cx.spawn(async move |owner, cx| {
            let reply = receiver.recv().await;
            let _ = owner.update(cx, |this, cx| {
                if !this.tree_scope_current(&scope) {
                    return;
                }
                let remaining = MAX_OBJECTS.saturating_sub(
                    this.tree
                        .redis_pages
                        .iter()
                        .filter(|(s, _)| **s != scope)
                        .map(|(_, p)| p.items.len())
                        .sum::<usize>(),
                );
                let Some(page) = this.tree.redis_pages.get_mut(&scope) else {
                    return;
                };
                if page.sequence != sequence {
                    return;
                }
                page.busy = false;
                match reply {
                    Ok(Ok(Reply::RedisKeys { items, cursor })) => {
                        let mut seen = page
                            .items
                            .iter()
                            .map(|i| i.key.clone().unwrap_or_else(|| i.name.as_bytes().to_vec()))
                            .collect::<HashSet<_>>();
                        let mut truncated = false;
                        for item in items {
                            if page.items.len() >= 5000.min(remaining) {
                                truncated = true;
                                break;
                            }
                            if seen.insert(
                                item.key
                                    .clone()
                                    .unwrap_or_else(|| item.name.as_bytes().to_vec()),
                            ) {
                                page.items.push(item);
                            }
                        }
                        page.cursor = cursor;
                        if truncated
                            || page.items.len() >= 5000.min(remaining) && page.cursor.is_some()
                        {
                            page.error = Some("database.tree.limit".into());
                        }
                    }
                    Ok(Err(error)) => {
                        page.error = Some(error);
                    }
                    _ => {
                        page.error = Some("mcp.failed".into());
                    }
                }
                this.tree.revision += 1;
                cx.notify();
            });
        })
        .detach();
    }
    pub(super) fn redis_load_row(&self, scope: Scope, cx: &mut Context<Self>) -> AnyElement {
        let Some(page) = self.tree.redis_pages.get(&scope) else {
            if self.tree.redis_pages.len() >= 32 {
                return div()
                    .pl(px(58.))
                    .text_xs()
                    .child(t(cx, "database.tree.limit"))
                    .into_any_element();
            }
            let owner = cx.entity().downgrade();
            cx.defer(move |cx| {
                let _ = owner.update(cx, |this, cx| {
                    if !this.tree.redis_pages.contains_key(&scope) {
                        this.scan_redis_scope(scope.id, scope.database, false, cx);
                    }
                });
            });
            return div()
                .pl(px(58.))
                .text_xs()
                .child(t(cx, "redis.loading"))
                .into_any_element();
        };
        if !page.busy && page.error.is_none() && page.cursor.is_some() {
            let owner = cx.entity().downgrade();
            cx.defer(move |cx| {
                let _ = owner.update(cx, |this, cx| {
                    this.scan_redis_scope(scope.id, scope.database, true, cx)
                });
            });
        }
        div()
            .pl(px(58.))
            .text_xs()
            .text_color(cx.theme().muted_foreground)
            .child(
                page.error
                    .as_ref()
                    .map(|e| crate::locale::message(cx, e))
                    .unwrap_or_else(|| t(cx, "redis.loading")),
            )
            .into_any_element()
    }
    pub(super) fn redis_controls_row(&self, scope: Scope, cx: &mut Context<Self>) -> AnyElement {
        let Some(input) = self.tree.redis_inputs.get(&scope) else {
            return div().into_any_element();
        };
        div()
            .h_flex()
            .pl(px(58.))
            .pr_1()
            .min_w_0()
            .child(Input::new(input).cleanable(true).small().w_full())
            .capture_action(
                cx.listener(move |this, _: &gpui_component::input::Enter, _, cx| {
                    this.scan_redis_scope(scope.id, scope.database.clone(), false, cx);
                }),
            )
            .into_any_element()
    }
    pub(super) fn append_redis_rows(&self, scope: &Scope, rows: &mut Vec<Row>) {
        let Some(page) = self.tree.redis_pages.get(scope) else {
            return;
        };
        for entry in key_tree_rows(&page.items, |prefix| {
            self.navigation
                .tree_nodes
                .contains(&scope.key(&format!("redis-folder:{prefix}")))
        }) {
            match entry {
                KeyRow::Folder(prefix, depth) => {
                    rows.push(Row::RedisFolder(scope.clone(), prefix, depth))
                }
                KeyRow::Key(index) => {
                    rows.push(Row::RedisKey(scope.clone(), page.items[index].clone()))
                }
            }
        }
    }
    pub(super) fn redis_database_actions(
        &self,
        scope: Scope,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let count = self
            .tree
            .redis_stats
            .get(&scope.id)
            .and_then(|(_, stats)| stats.iter().find(|(db, _, _, _)| db == &scope.database))
            .and_then(|(_, count, _, _)| *count)
            .map(|v| v.to_string())
            .unwrap_or_else(|| "?".into());
        let filter_scope = scope.clone();
        let create_scope = scope.clone();
        div()
            .h_flex()
            .items_center()
            .gap_1()
            .child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(format!("Keys: {count}")),
            )
            .child(
                Button::new(SharedString::from(scope.key("key-filter")))
                    .ghost()
                    .small()
                    .icon(IconName::Search)
                    .tooltip(t(cx, "redis.filter"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if !this.tree_select(&filter_scope, cx) {
                            return;
                        }
                        this.navigation
                            .tree_nodes
                            .insert(filter_scope.key("database"));
                        let key = (filter_scope.id, filter_scope.database.clone());
                        if !this.tree.redis_key_filters.remove(&key) {
                            this.tree.redis_key_filters.insert(key);
                            let input = this
                                .tree
                                .redis_inputs
                                .entry(filter_scope.clone())
                                .or_insert_with(|| {
                                    cx.new(|cx| {
                                        InputState::new(window, cx)
                                            .placeholder(t(cx, "redis.key_filter_hint"))
                                    })
                                })
                                .clone();
                            input.update(cx, |input, cx| input.focus(window, cx));
                        }
                        this.tree.revision += 1;
                        cx.notify();
                    })),
            )
            .child(
                Button::new(SharedString::from(scope.key("create-key")))
                    .ghost()
                    .small()
                    .icon(IconName::Plus)
                    .tooltip(t(cx, "redis.create_key"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.redis_create_dialog(create_scope.clone(), "string", window, cx)
                    })),
            )
            .into_any_element()
    }
    pub(super) fn redis_folder_row(
        &self,
        scope: Scope,
        prefix: String,
        depth: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let key = scope.key(&format!("redis-folder:{prefix}"));
        let open = self.navigation.tree_nodes.contains(&key);
        let owner = cx.entity().downgrade();
        let delete_prefix = prefix.clone();
        let delete_scope = scope.clone();
        crate::context_menu::scoped(
            SharedString::from(format!("redis-folder-menu-{key}")),
            Button::new(SharedString::from(key.clone()))
                .ghost()
                .w_full()
                .justify_start()
                .pl(px(58. + depth as f32 * 16.))
                .icon(if open {
                    IconName::ChevronDown
                } else {
                    IconName::ChevronRight
                })
                .child(
                    div()
                        .h_flex()
                        .gap_1()
                        .items_center()
                        .child(gpui_component::Icon::new(IconName::FolderOpen).size_4())
                        .child(
                            prefix
                                .strip_suffix(':')
                                .unwrap_or(&prefix)
                                .rsplit(':')
                                .next()
                                .unwrap_or("")
                                .to_string(),
                        ),
                )
                .tooltip(prefix)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.tree_toggle(key.clone(), cx);
                })),
            move |menu, _, cx| {
                let owner = owner.clone();
                let prefix = delete_prefix.clone();
                let scope = delete_scope.clone();
                menu.item(
                    PopupMenuItem::new(t(cx, "redis.directory.delete")).on_click(
                        move |_, window, cx| {
                            let _ = owner.update(cx, |this, cx| {
                                this.redis_delete_directory(
                                    scope.clone(),
                                    prefix.clone(),
                                    window,
                                    cx,
                                )
                            });
                        },
                    ),
                )
            },
        )
        .into_any_element()
    }
    fn redis_delete_directory(
        &mut self,
        scope: Scope,
        prefix: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let receiver = self.mcp_request(
            scope.id,
            scope.generation,
            scope.database.clone(),
            Action::RedisPrefixPrepare {
                prefix: prefix.clone().into_bytes(),
            },
            cx,
        );
        cx.spawn_in(window, async move |owner, cx| {
            let reply = receiver.recv().await;
            let _ = owner.update_in(cx, |_this, window, cx| match reply {
                Ok(Ok(Reply::RedisPrefixPlan { token, count })) => {
                    let owner = cx.entity().downgrade();
                    let body = crate::locale::tr(
                        cx,
                        "redis.directory.confirm_body",
                        &[
                            ("database", &scope.database),
                            ("prefix", &prefix),
                            ("count", &count.to_string()),
                        ],
                    );
                    feedback::confirm(
                        t(cx, "redis.directory.delete"),
                        body,
                        window,
                        cx,
                        move |_, cx| {
                            let owner = owner.clone();
                            let scope = scope.clone();
                            let token = token.clone();
                            cx.defer(move |cx| {
                                let _ = owner.update(cx, |this, cx| {
                                    let receiver = this.mcp_request(
                                        scope.id,
                                        scope.generation,
                                        scope.database.clone(),
                                        Action::RedisPrefixDelete {
                                            token,
                                            confirmed: true,
                                        },
                                        cx,
                                    );
                                    cx.spawn(async move |owner, cx| {
                                        let reply = receiver.recv().await;
                                        let _ = owner.update(cx, |this, cx| {
                                            match reply {
                                                Ok(Ok(Reply::Executed)) => {
                                                    this.tree.redis_stats.remove(&scope.id);
                                                    if this.tree_scope_current(&scope) {
                                                        this.scan_redis(
                                                            scope.id,
                                                            scope.database.clone(),
                                                            false,
                                                            cx,
                                                        );
                                                    }
                                                    feedback::success(t(cx, "feedback.saved"), cx);
                                                }
                                                Ok(Err(error)) => feedback::error(
                                                    crate::locale::message(cx, &error),
                                                    cx,
                                                ),
                                                _ => feedback::error(
                                                    t(cx, "redis.directory.partial"),
                                                    cx,
                                                ),
                                            }
                                            cx.notify();
                                        });
                                    })
                                    .detach();
                                });
                            });
                        },
                    );
                }
                Ok(Err(error)) => feedback::error(crate::locale::message(cx, &error), cx),
                _ => feedback::error(t(cx, "redis.directory.scan_failed"), cx),
            });
        })
        .detach();
    }
    pub(super) fn redis_create_dialog(
        &self,
        scope: Scope,
        default_kind: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = cx.new(|cx| InputState::new(window, cx));
        let kind = cx.new(|cx| InputState::new(window, cx).default_value(default_kind.to_owned()));
        let member = cx.new(|cx| InputState::new(window, cx));
        let value = cx.new(|cx| InputState::new(window, cx));
        let ttl = cx.new(|cx| {
            InputState::new(window, cx).validate(|text, _| text.bytes().all(|b| b.is_ascii_digit()))
        });
        let owner = cx.entity().downgrade();
        window.open_dialog(cx, move |dialog, _, cx| {
            let owner = owner.clone();
            let scope = scope.clone();
            let key = key.clone();
            let kind = kind.clone();
            let member = member.clone();
            let value = value.clone();
            let ttl = ttl.clone();
            dialog
                .title(t(cx, "redis.create_key"))
                .child(
                    div()
                        .v_flex()
                        .gap_2()
                        .child("Key")
                        .child(Input::new(&key).cleanable(true))
                        .child(t(cx, "redis.create.kind_hint"))
                        .child({
                            let selected = kind.read(cx).value();
                            let kind = kind.clone();
                            Button::new("redis-create-type")
                                .label(selected)
                                .dropdown_menu(move |mut menu, _, _| {
                                    for name in ["string", "hash", "list", "set", "zset"] {
                                        let kind = kind.clone();
                                        menu = menu.item(PopupMenuItem::new(name).on_click(
                                            move |_, window, cx| {
                                                kind.update(cx, |input, cx| {
                                                    input.set_value(name, window, cx)
                                                });
                                                cx.refresh_windows();
                                            },
                                        ));
                                    }
                                    menu
                                })
                        })
                        .when(
                            matches!(kind.read(cx).value().as_str(), "hash" | "zset"),
                            |form| {
                                form.child(t(
                                    cx,
                                    if kind.read(cx).value().as_str() == "hash" {
                                        "redis.create.hash_field"
                                    } else {
                                        "redis.create.score"
                                    },
                                ))
                                .child(Input::new(&member).cleanable(true))
                            },
                        )
                        .child(t(cx, "redis.create.value"))
                        .child(Input::new(&value).cleanable(true))
                        .child(t(cx, "redis.create.ttl_hint"))
                        .child(Input::new(&ttl).cleanable(true))
                        .child({
                            let mut shortcuts = div().h_flex().gap_2();
                            for (label, seconds) in [
                                ("redis.ttl.forever", ""),
                                ("redis.ttl.hour", "3600"),
                                ("redis.ttl.day", "86400"),
                                ("redis.ttl.week", "604800"),
                            ] {
                                let ttl = ttl.clone();
                                shortcuts = shortcuts.child(
                                    Button::new(label).small().label(t(cx, label)).on_click(
                                        move |_, window, cx| {
                                            ttl.update(cx, |input, cx| {
                                                input.set_value(seconds, window, cx)
                                            })
                                        },
                                    ),
                                );
                            }
                            shortcuts
                        }),
                )
                .footer(move |_, _, _, cx| {
                    let owner = owner.clone();
                    let scope = scope.clone();
                    let key = key.clone();
                    let kind = kind.clone();
                    let member = member.clone();
                    let value = value.clone();
                    let ttl = ttl.clone();
                    vec![
                        feedback::actions()
                            .child(feedback::close_button(cx))
                            .child(
                                Button::new("create-redis-key")
                                    .label(t(cx, "redis.create_key"))
                                    .on_click(move |_, window, cx| {
                                        let ttl_value = ttl.read(cx).value();
                                        let parsed = if ttl_value.trim().is_empty() {
                                            None
                                        } else {
                                            match ttl_value.trim().parse::<u64>() {
                                                Ok(v) if v > 0 && v <= 2_147_483_647 => Some(v),
                                                _ => {
                                                    feedback::error(
                                                        t(cx, "redis.write_invalid"),
                                                        cx,
                                                    );
                                                    return;
                                                }
                                            }
                                        };
                                        let key = key.read(cx).value().to_string();
                                        if key.is_empty()
                                            || key.len() > 4096
                                            || member.read(cx).value().len() > 65536
                                            || value.read(cx).value().len() > 65536
                                        {
                                            feedback::error(t(cx, "redis.write_invalid"), cx);
                                            return;
                                        }
                                        let action = Action::RedisCreate {
                                            key: key.clone(),
                                            kind: kind.read(cx).value().to_string(),
                                            member: member.read(cx).value().to_string(),
                                            value: value.read(cx).value().to_string(),
                                            ttl: parsed,
                                            confirmed: true,
                                        };
                                        let owner = owner.clone();
                                        let scope = scope.clone();
                                        window.close_dialog(cx);
                                        feedback::confirm(
                                            t(cx, "redis.create_key"),
                                            crate::locale::tr(
                                                cx,
                                                "redis.create.confirm",
                                                &[("database", &scope.database), ("key", &key)],
                                            ),
                                            window,
                                            cx,
                                            move |_, cx| {
                                                let owner = owner.clone();
                                                let scope = scope.clone();
                                                let action = action.clone();
                                                cx.defer(move |cx| {
                                                    let _ = owner.update(cx, |this, cx| {
                                                        let receiver = this.mcp_request(
                                                            scope.id,
                                                            scope.generation,
                                                            scope.database.clone(),
                                                            action,
                                                            cx,
                                                        );
                                                        cx.spawn(async move |owner, cx| {
                                                            let reply = receiver.recv().await;
                                                            let _ = owner.update(cx, |this, cx| {
                                                                match reply {
                                                                    Ok(Ok(Reply::Executed)) => {
                                                                        this.tree
                                                                            .redis_stats
                                                                            .remove(&scope.id);
                                                                        if this.tree_scope_current(
                                                                            &scope,
                                                                        ) && this
                                                                            .selected_database
                                                                            .as_ref()
                                                                            == Some(&(
                                                                                scope.id,
                                                                                scope
                                                                                    .database
                                                                                    .clone(),
                                                                            ))
                                                                        {
                                                                            this.scan_redis(
                                                                                scope.id,
                                                                                scope
                                                                                    .database
                                                                                    .clone(),
                                                                                false,
                                                                                cx,
                                                                            );
                                                                        }
                                                                        feedback::success(
                                                                            t(cx, "feedback.saved"),
                                                                            cx,
                                                                        );
                                                                    }
                                                                    Ok(Err(error)) => {
                                                                        feedback::error(
                                                                            crate::locale::message(
                                                                                cx, &error,
                                                                            ),
                                                                            cx,
                                                                        )
                                                                    }
                                                                    _ => feedback::error(
                                                                        t(cx, "redis.write_failed"),
                                                                        cx,
                                                                    ),
                                                                }
                                                            });
                                                        })
                                                        .detach();
                                                    });
                                                });
                                            },
                                        );
                                    }),
                            )
                            .into_any_element(),
                    ]
                })
        });
    }
    pub(super) fn redis_key_row(
        &self,
        scope: Scope,
        item: ObjectItem,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let bytes = item.key.as_deref().unwrap_or(item.name.as_bytes());
        let hex = bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
        Button::new(SharedString::from(format!(
            "redis-tree-key-{}-{}",
            scope.id, hex
        )))
        .ghost()
        .w_full()
        .justify_start()
        .pl(px(82.
            + item.name.as_str().matches(':').count().min(32) as f32
                * 16.))
        .icon(IconName::File)
        .label(
            if item
                .key
                .as_ref()
                .is_none_or(|key| std::str::from_utf8(key).is_ok())
            {
                item.name
                    .rsplit(':')
                    .next()
                    .unwrap_or(&item.name)
                    .to_string()
            } else {
                item.name.clone()
            },
        )
        .tooltip(item.name.clone())
        .on_click(cx.listener(move |_, event: &ClickEvent, _, cx| {
            if event.click_count() == 2 {
                cx.emit(OpenTable {
                    connection: scope.id,
                    database: scope.database.clone(),
                    object: Object {
                        schema: hex.clone(),
                        name: item.name.clone(),
                        kind: "redis-key".into(),
                        comment: String::new(),
                        parent: hex.clone(),
                    },
                    mode: crate::table_view::Mode::Grid,
                    generation: scope.generation,
                    kind: DatabaseKind::Redis,
                    writable: false,
                    mysql_raw_gbk: false,
                });
            }
        }))
        .into_any_element()
    }
}

#[derive(Debug, PartialEq)]
enum KeyRow {
    Folder(String, usize),
    Key(usize),
}
fn key_tree_rows(items: &[ObjectItem], expanded: impl Fn(&str) -> bool) -> Vec<KeyRow> {
    #[derive(Default)]
    struct Node {
        children: std::collections::BTreeMap<String, Node>,
        leaves: Vec<usize>,
    }
    fn visit(
        node: &Node,
        prefix: &str,
        depth: usize,
        expanded: &impl Fn(&str) -> bool,
        rows: &mut Vec<KeyRow>,
    ) {
        let mut children = node.children.iter().collect::<Vec<_>>();
        children.sort_by(|(a, an), (b, bn)| {
            an.children
                .is_empty()
                .cmp(&bn.children.is_empty())
                .then_with(|| a.to_lowercase().cmp(&b.to_lowercase()))
                .then_with(|| a.cmp(b))
        });
        for (name, child) in children {
            if !child.children.is_empty() {
                let next = format!("{prefix}{name}:");
                rows.push(KeyRow::Folder(next.clone(), depth));
                if expanded(&next) {
                    visit(child, &next, depth + 1, expanded, rows);
                }
            }
            rows.extend(child.leaves.iter().map(|i| KeyRow::Key(*i)));
        }
    }
    let mut root = Node::default();
    for (index, item) in items.iter().enumerate() {
        let bytes = item.key.as_deref().unwrap_or(item.name.as_bytes());
        let mut node = &mut root;
        if let Ok(key) = std::str::from_utf8(bytes) {
            for part in key.splitn(33, ':') {
                node = node.children.entry(part.into()).or_default();
            }
        } else {
            node = node.children.entry(item.name.clone()).or_default();
        }
        node.leaves.push(index);
    }
    let mut rows = Vec::new();
    visit(&root, "", 0, &expanded, &mut rows);
    rows
}
#[cfg(test)]
mod tests {
    use super::{KeyRow, ObjectItem, key_tree_rows};
    #[test]
    fn directories_precede_leaves_and_siblings_are_alphabetical() {
        let items = ["z:two", "BlickUids", "a:two", "a:one", "a"]
            .map(|name| ObjectItem::new(String::new(), name.into(), "redis-key".into()));
        assert_eq!(
            key_tree_rows(&items, |_| true),
            vec![
                KeyRow::Folder("a:".into(), 0),
                KeyRow::Key(3),
                KeyRow::Key(2),
                KeyRow::Key(4),
                KeyRow::Folder("z:".into(), 0),
                KeyRow::Key(0),
                KeyRow::Key(1)
            ]
        );
        assert_eq!(
            key_tree_rows(&items, |_| false),
            vec![
                KeyRow::Folder("a:".into(), 0),
                KeyRow::Key(4),
                KeyRow::Folder("z:".into(), 0),
                KeyRow::Key(1)
            ]
        );
    }
}
