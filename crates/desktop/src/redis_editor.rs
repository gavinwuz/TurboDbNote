use super::*;
use turbodbn_services::database::redis_value::Mutation;

impl TableView {
    fn redis_scope_preview(&self, body: SharedString, cx: &App) -> SharedString {
        let profile = self
            .notebook
            .as_ref()
            .map(|n| n.saved.profile.clone())
            .or_else(|| {
                self.source
                    .upgrade()
                    .and_then(|s| s.read(cx).note_profile(self.target.connection).cloned())
            });
        let (name, environment) = profile
            .map(|p| {
                (
                    p.name,
                    if p.environment.is_empty() {
                        "—".into()
                    } else {
                        p.environment
                    },
                )
            })
            .unwrap_or_else(|| (self.target.connection.to_string(), "—".into()));
        format!(
            "{}: {name}\n{}: {environment}\n{body}",
            t(cx, "redis.preview.connection"),
            t(cx, "redis.preview.environment")
        )
        .into()
    }
    pub(super) fn redis_note_allowed(&self, command: &str, cx: &App) -> bool {
        let Some(note) = &self.notebook else {
            return true;
        };
        !note.stale
            && !note.page_only
            && note.access_mode.allows_note_effective(
                command,
                cx.global::<crate::preferences::Preferences>()
                    .database
                    .command_enabled(command),
            )
            && self
                .source
                .upgrade()
                .is_some_and(|s| s.read(cx).connection_snapshot_current(&note.saved))
    }
    fn redis_require(&self, command: &str, cx: &mut Context<Self>) -> bool {
        if self.redis_note_allowed(command, cx) {
            return true;
        }
        if let Some(note) = &self.notebook
            && let Some(advice) = crate::note_permissions::Advice::for_command(
                note.access_mode,
                &note.saved.profile,
                command,
                cx,
            )
        {
            cx.emit(advice);
        }
        crate::feedback::error(t(cx, "redis.note.mode_blocked"), cx);
        false
    }

    pub(super) fn redis_can_edit_row(&self, row: usize) -> bool {
        !self.busy
            && self.notebook.as_ref().is_none_or(|n| {
                !n.stale
                    && n.access_mode != turbodbn_services::access_mode::AccessMode::ReadOnly
                    && n.source.editable
            })
            && !self.redis_truncated
            && ["string", "hash", "list", "set", "zset"].contains(&self.redis_kind.as_str())
            && self.rows.values.get(row).is_some_and(|r| {
                r.iter()
                    .all(|v| v.as_ref().is_some_and(|v| !v.starts_with("hex:")))
            })
    }
    pub(super) fn redis_ttl_label(&self, cx: &App) -> SharedString {
        if self.redis_ttl == -3 {
            return t(cx, "redis.note.ttl_unknown");
        }
        if self.redis_ttl == -1 {
            return t(cx, "redis.ttl_persistent");
        }
        if self.redis_ttl < 0 {
            return t(cx, "redis.ttl_missing");
        }
        let seconds = self
            .redis_ttl
            .saturating_sub(self.redis_read_at.elapsed().as_secs() as i64)
            .max(0);
        if seconds == 0 {
            return t(cx, "redis.ttl_pending");
        }
        let time = crate::duration::redis_duration(seconds, cx);
        crate::locale::tr(cx, "redis.ttl_remaining", &[("time", &time)])
    }
    pub(super) fn redis_expiry(&self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy || !self.redis_require("update", cx) {
            return;
        }
        let remaining = self
            .redis_ttl
            .saturating_sub(self.redis_read_at.elapsed().as_secs() as i64);
        let initial = if remaining > 0 {
            remaining.to_string()
        } else {
            String::new()
        };
        let value = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(initial)
                .validate(|text, _| text.bytes().all(|b| b.is_ascii_digit()))
        });
        let unit = cx.new(|cx| InputState::new(window, cx).default_value("1"));
        let owner = cx.entity().downgrade();
        window.open_dialog(cx, move |dialog, _, cx| {
            let owner = owner.clone();
            let value = value.clone();
            let input = value.clone();
            let selected_unit = unit.clone();
            let mut presets = div().h_flex().gap_2();
            for (label, seconds) in [
                ("redis.ttl.forever", ""),
                ("redis.ttl.quarter", "900"),
                ("redis.ttl.hour", "3600"),
                ("redis.ttl.day", "86400"),
                ("redis.ttl.week", "604800"),
            ] {
                let input = value.clone();
                let preset_unit = unit.clone();
                presets = presets.child(Button::new(label).small().label(t(cx, label)).on_click(
                    move |_, window, cx| {
                        preset_unit.update(cx, |v, cx| v.set_value("1", window, cx));
                        input.update(cx, |input, cx| input.set_value(seconds, window, cx))
                    },
                ));
            }
            dialog
                .title(t(cx, "redis.ttl.edit"))
                .child(t(cx, "redis.ttl.help"))
                .child(
                    div()
                        .h_flex()
                        .gap_2()
                        .child(Input::new(&value).cleanable(true))
                        .child(
                            Button::new("expiry-unit")
                                .label(t(
                                    cx,
                                    match unit.read(cx).value().as_str() {
                                        "60" => "redis.ttl.unit_minutes",
                                        "3600" => "redis.ttl.unit_hours",
                                        "86400" => "redis.ttl.unit_days",
                                        _ => "redis.ttl.unit_seconds",
                                    },
                                ))
                                .dropdown_menu({
                                    let unit = unit.clone();
                                    move |mut menu, _, cx| {
                                        for (factor, label) in [
                                            ("1", "redis.ttl.unit_seconds"),
                                            ("60", "redis.ttl.unit_minutes"),
                                            ("3600", "redis.ttl.unit_hours"),
                                            ("86400", "redis.ttl.unit_days"),
                                        ] {
                                            let unit = unit.clone();
                                            menu = menu.item(
                                                PopupMenuItem::new(t(cx, label)).on_click(
                                                    move |_, window, cx| {
                                                        unit.update(cx, |v, cx| {
                                                            v.set_value(factor, window, cx)
                                                        })
                                                    },
                                                ),
                                            );
                                        }
                                        menu
                                    }
                                }),
                        ),
                )
                .child(presets)
                .child(
                    crate::feedback::actions()
                        .child(crate::feedback::close_button(cx))
                        .child(
                            Button::new("expiry-review")
                                .primary()
                                .label(t(cx, "feedback.confirm"))
                                .on_click(move |_, window, cx| {
                                    let text = input.read(cx).value().to_string();
                                    let seconds = if text.is_empty() {
                                        None
                                    } else {
                                        match text.parse::<u64>().ok().and_then(|n| {
                                            n.checked_mul(
                                                selected_unit
                                                    .read(cx)
                                                    .value()
                                                    .parse::<u64>()
                                                    .unwrap_or(1),
                                            )
                                        }) {
                                            Some(n) if n > 0 && n <= 315360000 => Some(n),
                                            _ => {
                                                crate::feedback::error(
                                                    t(cx, "redis.write_invalid"),
                                                    cx,
                                                );
                                                return;
                                            }
                                        }
                                    };
                                    window.close_dialog(cx);
                                    let _ = owner.update(cx, |this, cx| {
                                        let key = decode_key(&this.target.object.parent)
                                            .unwrap_or_else(|| {
                                                this.target.object.name.as_bytes().to_vec()
                                            });
                                        let body = crate::locale::tr(
                                            cx,
                                            "redis.ttl.confirm",
                                            &[
                                                ("database", &this.target.database),
                                                ("key", &this.target.object.name),
                                                (
                                                    "expiry",
                                                    &seconds
                                                        .map(|n| {
                                                            format!(
                                                                "{n} {}",
                                                                t(cx, "redis.ttl.unit_seconds")
                                                            )
                                                        })
                                                        .unwrap_or_else(|| {
                                                            t(cx, "redis.ttl.forever").to_string()
                                                        }),
                                                ),
                                            ],
                                        );
                                        let target = cx.entity().downgrade();
                                        let body = this.redis_scope_preview(body, cx);
                                        crate::feedback::confirm_preview(
                                            t(cx, "redis.ttl.edit"),
                                            body,
                                            window,
                                            cx,
                                            move |_, cx| {
                                                let _ = target.update(cx, |this, cx| {
                                                    this.request(
                                                        Action::RedisExpiry {
                                                            expected_deadline: None,
                                                            expected_kind: None,
                                                            key: key.clone(),
                                                            seconds,
                                                            confirmed: true,
                                                        },
                                                        cx,
                                                    )
                                                });
                                            },
                                        );
                                    });
                                }),
                        ),
                )
        });
    }
    pub(super) fn redis_footer(&self, cx: &Context<Self>) -> AnyElement {
        let actions = div()
            .h_flex()
            .gap_2()
            .flex_none()
            .child(self.document_controls(cx))
            .child(self.redis_actions(cx))
            .when(self.notebook.is_none(), |bar| {
                bar.child(
                    Button::new("redis-refresh")
                        .icon(crate::assets::refresh_icon())
                        .label(t(cx, "dbwork.refresh"))
                        .disabled(self.busy)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.offset = 0;
                            this.redis_cursor = "0".into();
                            this.load(cx);
                        })),
                )
            })
            .when(self.notebook.is_some(), |bar| {
                bar.child(
                    Button::new("redis-note-previous")
                        .icon(IconName::ChevronLeft)
                        .label(t(cx, "redis.note.previous"))
                        .disabled(self.busy || self.offset == 0)
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(note) = &this.notebook {
                                this.offset = note
                                    .redis_pages
                                    .range(..this.offset)
                                    .next_back()
                                    .map(|(n, _)| *n)
                                    .unwrap_or(0);
                                this.load(cx);
                            }
                        })),
                )
            })
            .child(
                Button::new("redis-more")
                    .icon(IconName::ChevronRight)
                    .label(t(cx, "redis.next"))
                    .disabled(self.busy || !self.more)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.offset += this.rows.values.len().max(1);
                        this.load(cx);
                    })),
            )
            .child(
                Button::new("redis-copy")
                    .icon(IconName::Copy)
                    .label(t(cx, "dbwork.copy"))
                    .disabled(self.sql.is_empty())
                    .on_click(cx.listener(|this, _, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(this.sql.clone()))
                    })),
            );
        div()
            .h_flex()
            .items_start()
            .gap_2()
            .min_w_0()
            .w_full()
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .h(px(44.))
                    .child(
                        div()
                            .id("redis-footer-scroll")
                            .h_flex()
                            .w_full()
                            .h(px(32.))
                            .overflow_x_scroll()
                            .track_scroll(&self.redis_toolbar_scroll)
                            .child(actions),
                    )
                    .child(
                        div()
                            .absolute()
                            .left_0()
                            .right_0()
                            .bottom_0()
                            .h(px(12.))
                            .child(
                                Scrollbar::horizontal(&self.redis_toolbar_scroll)
                                    .scrollbar_show(ScrollbarShow::Always),
                            ),
                    ),
            )
            .when(self.notebook.is_some(), |bar| {
                bar.child(
                    div()
                        .h_flex()
                        .gap_1()
                        .h(px(32.))
                        .items_center()
                        .flex_shrink_0()
                        .text_xs()
                        .when(self.busy, |v| {
                            v.child(gpui_component::spinner::Spinner::new().small())
                        })
                        .child(if self.busy {
                            t(cx, "dbwork.loading")
                        } else {
                            crate::locale::tr(
                                cx,
                                "redis.note.summary",
                                &[
                                    ("rows", &self.rows.values.len().to_string()),
                                    ("time", &crate::duration::elapsed(self.elapsed_ms)),
                                ],
                            )
                        }),
                )
            })
            .into_any_element()
    }
    pub(super) fn redis_actions(&self, cx: &Context<Self>) -> impl IntoElement {
        let can_delete = !self.busy
            && ["string", "hash", "list", "set", "zset"].contains(&self.redis_kind.as_str())
            && self.redis_note_allowed("delete", cx)
            && self.notebook.as_ref().is_none_or(|n| {
                n.source
                    .redis
                    .as_ref()
                    .is_some_and(|m| m.fingerprint.is_some())
            });
        div()
            .h_flex()
            .gap_1()
            .when(self.notebook.is_none(), |bar| {
                bar.child(
                    Button::new("redis-create")
                        .ghost()
                        .icon(IconName::Plus)
                        .tooltip(t(cx, "redis.create_key"))
                        .disabled(self.busy || self.notebook.is_some())
                        .on_click(
                            cx.listener(|this, _, window, cx| this.redis_new_key(window, cx)),
                        ),
                )
            })
            .when(
                ["hash", "set", "zset", "list"].contains(&self.redis_kind.as_str()),
                |bar| {
                    bar.child(
                        Button::new("redis-add")
                            .ghost()
                            .icon(IconName::Plus)
                            .label(t(cx, "redis.add_member"))
                            .disabled(
                                self.busy
                                    || !self.redis_note_allowed("insert", cx)
                                    || !["hash", "set", "zset", "list"]
                                        .contains(&self.redis_kind.as_str()),
                            )
                            .on_click(
                                cx.listener(|this, _, window, cx| {
                                    this.redis_edit(true, window, cx)
                                }),
                            ),
                    )
                },
            )
            .child(
                Button::new("redis-edit")
                    .ghost()
                    .icon(IconName::Settings2)
                    .label(t(cx, "redis.edit_value"))
                    .disabled(
                        self.busy
                            || !self.redis_note_allowed("update", cx)
                            || self.notebook.as_ref().is_some_and(|n| !n.source.editable)
                            || self.redis_truncated
                            || self.rows.values.is_empty()
                            || (self.redis_kind != "string" && self.selected.is_none()),
                    )
                    .on_click(
                        cx.listener(|this, _, window, cx| this.redis_edit(false, window, cx)),
                    ),
            )
            .child(
                Button::new("redis-delete")
                    .ghost()
                    .icon(
                        gpui_component::Icon::new(IconName::Delete).text_color(if can_delete {
                            cx.theme().danger
                        } else {
                            cx.theme().muted_foreground
                        }),
                    )
                    .tooltip(t(
                        cx,
                        if self.notebook.as_ref().is_some_and(|n| {
                            n.source
                                .redis
                                .as_ref()
                                .is_none_or(|m| m.fingerprint.is_none())
                        }) {
                            "redis.note.snapshot_required"
                        } else {
                            "redis.delete_key"
                        },
                    ))
                    .disabled(!can_delete)
                    .on_click(cx.listener(|this, _, window, cx| {
                        let Some(key) = decode_key(&this.target.object.parent) else {
                            return;
                        };
                        this.confirm_redis(
                            Mutation {
                                key,
                                kind: this.redis_kind.clone(),
                                member: String::new(),
                                expected: None,
                                value: String::new(),
                                delete: true,
                                delete_fingerprint: None,
                            },
                            window,
                            cx,
                        );
                    })),
            )
    }
    fn redis_new_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.notebook.is_some() {
            return;
        }
        if self.busy {
            return;
        }
        let source = self.source.clone();
        let target = self.target.clone();
        let kind = self.redis_kind.clone();
        cx.defer_in(window, move |_, window, cx| {
            let _ = source.update(cx, |database, cx| {
                database.create_redis_key(
                    target.connection,
                    target.generation,
                    target.database,
                    if ["string", "hash", "list", "set", "zset"].contains(&kind.as_str()) {
                        &kind
                    } else {
                        "string"
                    },
                    window,
                    cx,
                )
            });
        });
    }
    pub(super) fn redis_edit(&mut self, append: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !self.redis_require(if append { "insert" } else { "update" }, cx) {
            return;
        }
        if self.busy {
            return;
        }
        if append && !["hash", "list", "set", "zset"].contains(&self.redis_kind.as_str()) {
            return;
        }
        if !append && self.notebook.as_ref().is_some_and(|n| !n.source.editable) {
            crate::feedback::error(t(cx, "redis.note.metadata_readonly"), cx);
            return;
        }
        if !append && !self.redis_can_edit_row(self.selected.map(|s| s.0).unwrap_or(0)) {
            crate::feedback::error(t(cx, "redis.binary_readonly"), cx);
            return;
        }
        let row = self
            .rows
            .values
            .get(self.selected.map(|s| s.0).unwrap_or(0));
        let member = if append || self.redis_kind == "string" {
            String::new()
        } else {
            row.and_then(|r| r.first())
                .and_then(Clone::clone)
                .unwrap_or_default()
        };
        let old = if append {
            None
        } else {
            row.and_then(|r| r.last()).and_then(Clone::clone)
        };
        let key_input = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(member.clone())
                .placeholder(t(
                    cx,
                    if self.redis_kind == "hash" {
                        "redis.create.hash_field"
                    } else {
                        "redis.member_name"
                    },
                ))
        });
        let value_input = cx.new(|cx| {
            InputState::new(window, cx)
                .multi_line(self.redis_kind != "zset")
                .default_value(old.clone().unwrap_or_default())
        });
        let owner = cx.entity().downgrade();
        let kind = self.redis_kind.clone();
        let key = decode_key(&self.target.object.parent).unwrap_or_default();
        window.open_dialog(cx, move |dialog, _, cx| {
            let owner = owner.clone();
            let key_input = key_input.clone();
            let value_input = value_input.clone();
            let kind = kind.clone();
            let key = key.clone();
            let old = old.clone();
            let member = member.clone();
            dialog
                .overlay_closable(false)
                .on_ok(|_, _, _| false)
                .title(t(
                    cx,
                    if append {
                        "redis.add_member"
                    } else {
                        "redis.edit_value"
                    },
                ))
                .w(px(560.))
                .when(append && ["hash", "zset"].contains(&kind.as_str()), |el| {
                    el.child(Input::new(&key_input).cleanable(true))
                })
                .when(!append && kind != "string", |dialog| {
                    dialog.child(div().text_sm().child(crate::locale::tr(
                        cx,
                        "redis.edit.member",
                        &[("member", &member)],
                    )))
                })
                .child(t(
                    cx,
                    if kind == "zset" {
                        "redis.create.score"
                    } else {
                        "redis.create.value"
                    },
                ))
                .child(if kind == "zset" {
                    Input::new(&value_input).cleanable(true).into_any_element()
                } else {
                    crate::feedback::editable_multiline(&value_input, false, cx)
                        .h(px(160.))
                        .into_any_element()
                })
                .footer(move |_, _, _, cx| {
                    let owner = owner.clone();
                    let key_input = key_input.clone();
                    let value_input = value_input.clone();
                    let kind = kind.clone();
                    let key = key.clone();
                    let old = old.clone();
                    let member = member.clone();
                    vec![
                        crate::feedback::actions()
                            .child(crate::feedback::close_button(cx))
                            .child(
                                Button::new("redis-review")
                                    .primary()
                                    .label(t(cx, "feedback.confirm"))
                                    .on_click(move |_, window, cx| {
                                        let entered = key_input.read(cx).value().to_string();
                                        let change = Mutation {
                                            key: key.clone(),
                                            kind: kind.clone(),
                                            member: if append { entered } else { member.clone() },
                                            expected: old.clone(),
                                            value: value_input.read(cx).value().to_string(),
                                            delete: false,
                                            delete_fingerprint: None,
                                        };
                                        if let Err(error) = change.validate() {
                                            crate::feedback::error(
                                                crate::locale::message(cx, &error),
                                                cx,
                                            );
                                            return;
                                        }
                                        window.close_dialog(cx);
                                        let _ = owner.update(cx, |this, cx| {
                                            this.confirm_redis(change, window, cx)
                                        });
                                    }),
                            ),
                    ]
                })
        });
    }
    fn confirm_redis(&self, change: Mutation, window: &mut Window, cx: &mut Context<Self>) {
        if !self.redis_require(change.command(), cx) {
            return;
        }
        let owner = cx.entity().downgrade();
        let title = t(
            cx,
            if change.delete {
                "redis.delete_key"
            } else {
                "redis.edit_value"
            },
        );
        let mut body = crate::locale::tr(
            cx,
            if change.delete {
                "redis.delete_confirm"
            } else {
                "redis.write_confirm"
            },
            &[
                ("database", &self.target.database),
                (
                    "key",
                    &turbodbn_services::database::redis_value::display(&change.key),
                ),
            ],
        );
        if !change.delete {
            let old = change
                .expected
                .as_deref()
                .map(|v| if v.is_empty() { "\"\"" } else { v })
                .unwrap_or("—");
            let value = if change.value.is_empty() {
                "\"\""
            } else {
                &change.value
            };
            let mut detail = format!(
                "{}: {old}\n{}: {value}",
                t(cx, "redis.preview.original"),
                t(cx, "redis.preview.new")
            );
            if change.kind != "string" {
                detail = format!(
                    "{}: {}\n{detail}",
                    t(cx, "redis.preview.member"),
                    if change.member.is_empty() {
                        "\"\""
                    } else {
                        &change.member
                    }
                );
            }
            body = format!("{body}\n\n{detail}").into();
        }
        let body = self.redis_scope_preview(body, cx);
        crate::feedback::confirm_preview(title, body, window, cx, move |_, cx| {
            let _ = owner.update(cx, |this, cx| {
                if !this.busy {
                    this.offset = 0;
                    this.redis_cursor = "0".into();
                    this.request(Action::RedisWrite(change.clone()), cx);
                }
            });
        });
    }
}

fn decode_key(hex: &str) -> Option<Vec<u8>> {
    if !hex.len().is_multiple_of(2) {
        return None;
    }
    hex.as_bytes()
        .chunks(2)
        .map(|c| {
            std::str::from_utf8(c)
                .ok()
                .and_then(|v| u8::from_str_radix(v, 16).ok())
        })
        .collect()
}
