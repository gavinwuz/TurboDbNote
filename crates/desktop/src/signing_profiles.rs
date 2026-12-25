use super::*;
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(super) struct Profile {
    #[serde(default = "default_source")]
    source: String,
    alias: String,
    rule: String,
    key: String,
    #[serde(default)]
    input: String,
    #[serde(default)]
    parameters: Vec<StoredParameter>,
    #[serde(default)]
    saved_at: Option<i64>,
}
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(super) struct StoredParameter {
    name: String,
    kind: String,
    value: String,
    enabled: bool,
}
pub(super) struct State {
    pub alias: Entity<InputState>,
    filter: Entity<InputState>,
    editing: bool,
    original_alias: Option<String>,
    profiles: Vec<Profile>,
    loaded: bool,
    ready: bool,
    scroll: ScrollHandle,
    _subs: Vec<Subscription>,
}
impl State {
    pub fn new(window: &mut Window, cx: &mut Context<Tools>) -> Self {
        let alias =
            cx.new(|cx| InputState::new(window, cx).placeholder(t(cx, "tools.crypto.alias")));
        let filter = cx
            .new(|cx| InputState::new(window, cx).placeholder(t(cx, "tools.sign_profiles.filter")));
        let subs = [&alias, &filter]
            .into_iter()
            .map(|field| cx.observe(field, |_, _, cx| cx.notify()))
            .collect();
        Self {
            alias,
            filter,
            editing: false,
            original_alias: None,
            profiles: vec![],
            loaded: false,
            ready: false,
            scroll: ScrollHandle::new(),
            _subs: subs,
        }
    }
}
fn default_source() -> String {
    "URL".into()
}
const SLOT: uuid::Uuid = uuid::Uuid::from_u128(0x69b219d9d8d24a5a87efdb8d43d2612a);
fn write(owner: WeakEntity<Tools>, profiles: Vec<Profile>, cx: &mut App) {
    cx.defer(move |cx| {
        let _ = owner.update(cx, |this, cx| {
            this.sign_profiles.ready = false;
            cx.notify();
        });
        cx.spawn(async move |cx| {
            let saved = profiles.clone();
            let result = cx
                .background_executor()
                .spawn(async move {
                    let text = serde_json::to_string(&saved).map_err(|_| ())?;
                    let blob =
                        turbodbn_services::password_protection::protect_document(SLOT, &text)
                            .map_err(|_| ())?;
                    let path = crate::preferences::Preferences::path()
                        .map_err(|_| ())?
                        .with_file_name("sign-profiles-unused.json");
                    crate::app_store::save(&path, "sign-profiles", &blob, 1024 * 1024)
                        .map_err(|_| ())
                })
                .await;
            let _ = owner.update(cx, |this, cx| {
                this.sign_profiles.ready = true;
                if result.is_ok() {
                    this.sign_profiles.original_alias = if profiles
                        .iter()
                        .any(|p| p.alias == this.sign_profiles.alias.read(cx).value().as_ref())
                    {
                        Some(this.sign_profiles.alias.read(cx).value().to_string())
                    } else {
                        None
                    };
                    this.sign_profiles.profiles = profiles;
                    this.sign_profiles.editing = false;
                    crate::feedback::success(t(cx, "tools.sign_profiles.saved"), cx);
                } else {
                    crate::feedback::error(t(cx, "tools.crypto.store_error"), cx);
                }
                cx.notify();
            });
        })
        .detach();
    });
}
impl Tools {
    fn apply_sign_profile(&mut self, p: &Profile, window: &mut Window, cx: &mut Context<Self>) {
        self.sign_source = match p.source.as_str() {
            "JSON" => "JSON",
            "Form-data" => "Form-data",
            "x-www-form-urlencoded" => "x-www-form-urlencoded",
            "CSV" => "CSV",
            _ => "URL",
        };
        self.sign_profiles.original_alias = Some(p.alias.clone());
        self.sign_profiles
            .alias
            .update(cx, |s, cx| s.set_value(p.alias.clone(), window, cx));
        self.sign_url
            .update(cx, |s, cx| s.set_value(p.input.clone(), window, cx));
        self.sign_extracted = None;
        self.sign_parameters_dirty = false;
        self.sign_rule
            .update(cx, |s, cx| s.set_value(p.rule.clone(), window, cx));
        self.sign_key
            .update(cx, |s, cx| s.set_value(p.key.clone(), window, cx));
        self.sign_params.clear();
        for stored in &p.parameters {
            let mut row = self.sign_row(
                turbodbn_services::utilities::sign_parameters::Parameter {
                    name: stored.name.clone(),
                    kind: stored.kind.clone(),
                    value: stored.value.clone(),
                },
                window,
                cx,
            );
            row.enabled = stored.enabled;
            self.sign_params.push(row);
        }
        self.sign_output
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.sign_status = None;
        self.sign_comparison = None;
        cx.notify();
    }
    fn load_sign_profiles(&mut self, cx: &mut Context<Self>) {
        if self.sign_profiles.loaded {
            return;
        }
        self.sign_profiles.loaded = true;
        cx.spawn(async move |owner, cx| {
            let result = cx
                .background_executor()
                .spawn(async {
                    let path = crate::preferences::Preferences::path()
                        .map_err(|_| ())?
                        .with_file_name("sign-profiles-unused.json");
                    let blob: Vec<u8> = crate::app_store::load(
                        &path,
                        "sign-profiles",
                        1024 * 1024,
                        |b: &Vec<u8>| b.len() < 1024 * 1024,
                    )
                    .map_err(|_| ())?;
                    if blob.is_empty() {
                        return Ok(Vec::new());
                    }
                    let text =
                        turbodbn_services::password_protection::unprotect_document(SLOT, &blob)
                            .map_err(|_| ())?;
                    let profiles: Vec<Profile> = serde_json::from_str(&text).map_err(|_| ())?;
                    if profiles.len() > 100
                        || profiles.iter().any(|p| {
                            p.alias.is_empty()
                                || p.alias.len() > 128
                                || p.key.len() > 4096
                                || p.rule.len() > 16384
                        })
                    {
                        return Err(());
                    }
                    Ok(profiles)
                })
                .await;
            let _ = owner.update(cx, |this, cx| {
                match result {
                    Ok(profiles) => {
                        this.sign_profiles.original_alias = if profiles
                            .iter()
                            .any(|p| p.alias == this.sign_profiles.alias.read(cx).value().as_ref())
                        {
                            Some(this.sign_profiles.alias.read(cx).value().to_string())
                        } else {
                            None
                        };
                        this.sign_profiles.profiles = profiles;
                        this.sign_profiles.ready = true;
                    }
                    Err(()) => crate::feedback::error(t(cx, "tools.crypto.store_error"), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }
    fn save_sign_profile(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.sign_profiles.ready {
            return;
        }
        let alias = self.sign_profiles.alias.read(cx).value().trim().to_owned();
        if alias.is_empty()
            || alias.len() > 128
            || self.sign_key.read(cx).value().len() > 4096
            || self.sign_rule.read(cx).value().len() > 16384
        {
            crate::feedback::error(t(cx, "tools.crypto.alias_error"), cx);
            return;
        }
        let mut profiles = self.sign_profiles.profiles.clone();
        let replacing = profiles.iter().any(|p| p.alias == alias);
        let renaming = self
            .sign_profiles
            .original_alias
            .as_ref()
            .is_some_and(|name| name != &alias);
        if renaming {
            profiles.retain(|p| Some(&p.alias) != self.sign_profiles.original_alias.as_ref());
        }
        if !replacing && profiles.len() >= 100 {
            crate::feedback::error(t(cx, "tools.crypto.alias_error"), cx);
            return;
        }
        let p = Profile {
            source: self.sign_source.into(),
            alias: alias.clone(),
            rule: self.sign_rule.read(cx).value().to_string(),
            key: self.sign_key.read(cx).value().to_string(),
            input: self.sign_url.read(cx).value().to_string(),
            parameters: self
                .sign_params
                .iter()
                .map(|row| StoredParameter {
                    name: row.name.read(cx).value().to_string(),
                    kind: row.kind.clone(),
                    value: row.value.read(cx).value().to_string(),
                    enabled: row.enabled,
                })
                .collect(),
            saved_at: Some(chrono::Utc::now().timestamp()),
        };
        if let Some(i) = profiles.iter().position(|p| p.alias == alias) {
            profiles[i] = p;
        } else {
            profiles.push(p);
        }
        let owner = cx.entity().downgrade();
        if replacing || renaming {
            crate::feedback::confirm(
                t(cx, "tools.crypto.replace"),
                t(cx, "tools.sign_profiles.replace"),
                window,
                cx,
                move |_, cx| write(owner.clone(), profiles.clone(), cx),
            );
        } else {
            write(owner, profiles, cx);
        }
    }
    fn delete_sign_profile(&mut self, alias: String, window: &mut Window, cx: &mut Context<Self>) {
        if !self.sign_profiles.ready {
            return;
        }
        let profiles = self
            .sign_profiles
            .profiles
            .iter()
            .filter(|p| p.alias != alias)
            .cloned()
            .collect::<Vec<_>>();
        let owner = cx.entity().downgrade();
        crate::feedback::confirm(
            t(cx, "tools.crypto.delete"),
            t(cx, "tools.sign_profiles.delete"),
            window,
            cx,
            move |_, cx| write(owner.clone(), profiles.clone(), cx),
        );
    }
    pub(super) fn signing_alias(&self, cx: &Context<Self>) -> Div {
        div()
            .h_flex()
            .gap_2()
            .child(if self.sign_profiles.editing {
                Input::new(&self.sign_profiles.alias)
                    .cleanable(true)
                    .w(px(240.))
                    .into_any_element()
            } else {
                div()
                    .font_semibold()
                    .truncate()
                    .max_w(px(240.))
                    .child(if self.sign_profiles.alias.read(cx).value().is_empty() {
                        t(cx, "tools.crypto.unnamed")
                    } else {
                        self.sign_profiles.alias.read(cx).value()
                    })
                    .into_any_element()
            })
            .child(
                Button::new("sign-alias-edit")
                    .ghost()
                    .icon(if self.sign_profiles.editing {
                        gpui_component::Icon::new(IconName::Check)
                    } else {
                        gpui_component::Icon::default().path("icons/note-edit-mode.svg")
                    })
                    .tooltip(t(cx, "tools.crypto.edit_alias"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.sign_profiles.editing = !this.sign_profiles.editing;
                        if this.sign_profiles.editing {
                            this.sign_profiles
                                .alias
                                .update(cx, |s, cx| s.focus(window, cx));
                        }
                        cx.notify();
                    })),
            )
    }
    pub(super) fn signing_workbench(
        &mut self,
        content: AnyElement,
        height: Pixels,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        use gpui_component::{
            menu::ContextMenuExt,
            resizable::{h_resizable, resizable_panel},
        };
        self.load_sign_profiles(cx);
        let filter = self.sign_profiles.filter.read(cx).value().to_lowercase();
        let mut profiles = self.sign_profiles.profiles.clone();
        profiles.sort_by(|a, b| b.saved_at.cmp(&a.saved_at).then(a.alias.cmp(&b.alias)));
        let list = div()
            .id("sign-profile-list")
            .v_flex()
            .gap_2()
            .flex_1()
            .min_h_0()
            .track_scroll(&self.sign_profiles.scroll)
            .overflow_y_scroll();
        let legacy_owner = cx.entity().downgrade();
        let mut list = list;
        let mut group = String::new();
        for (i, p) in profiles.into_iter().enumerate() {
            let alg = match p.rule.split_once('(').map(|v| v.0.trim()) {
                Some("MD5") => "MD5",
                Some("SHA1") => "SHA1",
                Some("SHA256") => "SHA256",
                Some("SHA512") => "SHA512",
                _ => "—",
            };
            if !format!("{} {alg}", p.alias)
                .to_lowercase()
                .contains(&filter)
            {
                continue;
            }
            let date = p
                .saved_at
                .and_then(|n| chrono::DateTime::from_timestamp(n, 0))
                .map(|d| {
                    d.with_timezone(&chrono::Local)
                        .format("%Y-%m-%d")
                        .to_string()
                })
                .unwrap_or_else(|| t(cx, "tools.crypto.unknown_date").to_string());
            if date != group {
                group = date.clone();
                list = list.child(
                    div()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .pt_2()
                        .child(date),
                );
            }
            let selected = self.sign_profiles.alias.read(cx).value().as_ref() == p.alias;
            let item = p.clone();
            let rename_profile = p.clone();
            let alias = p.alias.clone();
            let owner = cx.entity().downgrade();
            list = list.child(
                div()
                    .id(("sign-profile", i))
                    .p_2()
                    .rounded_md()
                    .cursor_pointer()
                    .when(selected, |d| d.bg(cx.theme().primary.opacity(0.14)))
                    .child(div().font_semibold().truncate().child(p.alias.clone()))
                    .child(
                        div()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child(format!(
                                "{alg} · {}",
                                t(
                                    cx,
                                    if p.key.is_empty() {
                                        "tools.sign_profiles.no_key"
                                    } else {
                                        "tools.sign_profiles.has_key"
                                    }
                                )
                            )),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, window, cx| {
                            this.sign_profiles.editing = false;
                            this.apply_sign_profile(&item, window, cx);
                        }),
                    )
                    .context_menu(move |menu, _, cx| {
                        let owner = owner.clone();
                        let alias = alias.clone();
                        let rename = rename_profile.clone();
                        let duplicate = rename_profile.clone();
                        let rename_owner = owner.clone();
                        let duplicate_owner = owner.clone();
                        menu.item(
                            PopupMenuItem::new(t(cx, "tools.crypto.edit_alias")).on_click(
                                move |_, window, cx| {
                                    let _ = rename_owner.update(cx, |this, cx| {
                                        this.apply_sign_profile(&rename, window, cx);
                                        this.sign_profiles.editing = true;
                                        cx.notify();
                                    });
                                },
                            ),
                        )
                        .item(
                            PopupMenuItem::new(t(cx, "tools.sign_profiles.save_as")).on_click(
                                move |_, window, cx| {
                                    let _ = duplicate_owner.update(cx, |this, cx| {
                                        this.apply_sign_profile(&duplicate, window, cx);
                                        this.sign_profiles.original_alias = None;
                                        this.sign_profiles
                                            .alias
                                            .update(cx, |s, cx| s.set_value("", window, cx));
                                        this.sign_profiles.editing = true;
                                        cx.notify();
                                    });
                                },
                            ),
                        )
                        .item(
                            PopupMenuItem::new(t(cx, "tools.crypto.delete")).on_click(
                                move |_, window, cx| {
                                    let _ = owner.update(cx, |this, cx| {
                                        this.delete_sign_profile(alias.clone(), window, cx)
                                    });
                                },
                            ),
                        )
                    }),
            );
        }
        let named_key = self.sign_key.clone();
        let side = div()
            .v_flex()
            .w_full()
            .h(height)
            .min_h_0()
            .p_2()
            .gap_2()
            .child(
                div()
                    .h_flex()
                    .justify_between()
                    .child(t(cx, "tools.sign_profiles.title"))
                    .child(
                        Button::new("sign-profile-more")
                            .ghost()
                            .icon(IconName::Ellipsis)
                            .dropdown_menu(move |menu, _, cx| {
                                let owner = legacy_owner.clone();
                                let named_key = named_key.clone();
                                menu.item(
                                    PopupMenuItem::new(t(cx, "tools.http.sign_keys")).on_click(
                                        move |_, window, cx| {
                                            crate::http_tool::extras::select_signing_key(
                                                named_key.clone(),
                                                window,
                                                cx,
                                            )
                                        },
                                    ),
                                )
                                .item(
                                    PopupMenuItem::new(t(cx, "tools.sign_profiles.legacy"))
                                        .on_click(move |_, window, cx| {
                                            let _ = owner.update(cx, |this, cx| {
                                                this.load_key(true, window, cx)
                                            });
                                        }),
                                )
                            }),
                    ),
            )
            .child(
                div()
                    .h_flex()
                    .gap_2()
                    .child(
                        Button::new("sign-profile-new")
                            .icon(IconName::Plus)
                            .label(t(cx, "tools.crypto.new"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.sign_profiles.original_alias = None;
                                this.sign_profiles.editing = true;
                                this.sign_profiles
                                    .alias
                                    .update(cx, |s, cx| s.set_value("", window, cx));
                                this.sign_rule.update(cx, |s, cx| {
                                    s.set_value("MD5(GameType+ServerID+{signKey})", window, cx)
                                });
                                this.sign_key
                                    .update(cx, |s, cx| s.set_value("", window, cx));
                                this.sign_url
                                    .update(cx, |s, cx| s.set_value("", window, cx));
                                this.sign_params.clear();
                                this.sign_extracted = None;
                                this.sign_parameters_dirty = false;
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("sign-profile-save")
                            .icon(IconName::Check)
                            .label(t(cx, "tools.crypto.save"))
                            .disabled(!self.sign_profiles.ready)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.save_sign_profile(window, cx)
                            })),
                    ),
            )
            .child(
                Input::new(&self.sign_profiles.filter)
                    .cleanable(true)
                    .w_full(),
            )
            .child(list);
        h_resizable("sign-workbench")
            .child(resizable_panel().child(content))
            .child(
                resizable_panel()
                    .size(px(260.))
                    .size_range(px(190.)..px(440.))
                    .child(
                        div()
                            .v_flex()
                            .size_full()
                            .min_h_0()
                            .items_start()
                            .justify_start()
                            .child(side),
                    ),
            )
            .into_any_element()
    }
}
