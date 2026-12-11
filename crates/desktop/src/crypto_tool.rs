use super::*;
use turbodbn_services::{
    password_protection,
    utilities::crypto::{self, Settings},
};
#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct Profile {
    alias: String,
    settings: Settings,
    #[serde(default)]
    saved_at: Option<i64>,
}
pub(super) struct CryptoTool {
    settings: Settings,
    key: Entity<InputState>,
    iv: Entity<InputState>,
    alias: Entity<InputState>,
    filter: Entity<InputState>,
    editing_alias: bool,
    input: Entity<InputState>,
    output: Entity<InputState>,
    decrypt: bool,
    busy: bool,
    revision: u64,
    profiles: Vec<Profile>,
    loaded: bool,
    store_ready: bool,
    profile_scroll: ScrollHandle,
    _subscriptions: Vec<Subscription>,
}
const SLOT: uuid::Uuid = uuid::Uuid::from_u128(0x523f1ed774ac40c7ab85e1d23b2cb121);
fn persist_profiles(owner: WeakEntity<CryptoTool>, profiles: Vec<Profile>, cx: &mut App) {
    cx.defer(move |cx| {
        let _ = owner.update(cx, |this, cx| {
            this.store_ready = false;
            cx.notify();
        });
        cx.spawn(async move |cx| {
            let saved = profiles.clone();
            let result = cx
                .background_executor()
                .spawn(async move {
                    let text = serde_json::to_string(&saved).map_err(|_| ())?;
                    let blob =
                        password_protection::protect_document(SLOT, &text).map_err(|_| ())?;
                    let path = crate::preferences::Preferences::path()
                        .map_err(|_| ())?
                        .with_file_name("crypto-profiles-unused.json");
                    crate::app_store::save(&path, "crypto-profiles", &blob, 1024 * 1024)
                        .map_err(|_| ())
                })
                .await;
            let _ = owner.update(cx, |this, cx| {
                this.store_ready = true;
                if result.is_ok() {
                    this.profiles = profiles;
                    this.editing_alias = false;
                    crate::feedback::success(t(cx, "tools.crypto.saved"), cx);
                } else {
                    crate::feedback::error(t(cx, "tools.crypto.store_error"), cx);
                }
                cx.notify();
            });
        })
        .detach();
    });
}

impl CryptoTool {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).multi_line(true));
        let output = cx.new(|cx| InputState::new(window, cx).multi_line(true));
        let alias =
            cx.new(|cx| InputState::new(window, cx).placeholder(t(cx, "tools.crypto.alias")));
        let filter =
            cx.new(|cx| InputState::new(window, cx).placeholder(t(cx, "tools.crypto.filter")));
        let subscriptions = [&input, &output, &alias, &filter]
            .into_iter()
            .map(|field| cx.observe(field, |_, _, cx| cx.notify()))
            .collect();
        Self {
            settings: Settings::default(),
            key: cx.new(|cx| InputState::new(window, cx).masked(true)),
            iv: cx.new(|cx| InputState::new(window, cx)),
            alias,
            filter,
            editing_alias: false,
            input,
            output,
            _subscriptions: subscriptions,
            decrypt: false,
            busy: false,
            revision: 0,
            profiles: vec![],
            loaded: false,
            store_ready: false,
            profile_scroll: ScrollHandle::new(),
        }
    }
    fn snapshot(&self, cx: &App) -> Settings {
        let mut s = self.settings.clone();
        s.key = self.key.read(cx).value().to_string();
        s.iv = self.iv.read(cx).value().to_string();
        s
    }
    fn load(&mut self, cx: &mut Context<Self>) {
        if self.loaded {
            return;
        }
        self.loaded = true;
        cx.spawn(async move |owner, cx| {
            let result = cx
                .background_executor()
                .spawn(async {
                    let path = crate::preferences::Preferences::path()
                        .map_err(|_| ())?
                        .with_file_name("crypto-profiles-unused.json");
                    let blob: Vec<u8> = crate::app_store::load(
                        &path,
                        "crypto-profiles",
                        1024 * 1024,
                        |b: &Vec<u8>| b.len() < 1024 * 1024,
                    )
                    .map_err(|_| ())?;
                    if blob.is_empty() {
                        return Ok(Vec::<Profile>::new());
                    }
                    let text =
                        password_protection::unprotect_document(SLOT, &blob).map_err(|_| ())?;
                    let values: Vec<Profile> = serde_json::from_str(&text).map_err(|_| ())?;
                    if values.len() > 100
                        || values.iter().any(|p| {
                            p.alias.is_empty()
                                || p.alias.len() > 128
                                || p.settings.key.len() > 4096
                                || p.settings.iv.len() > 4096
                        })
                    {
                        return Err(());
                    }
                    Ok(values)
                })
                .await;
            let _ = owner.update(cx, |this, cx| {
                match result {
                    Ok(values) => {
                        this.profiles = values;
                        this.store_ready = true;
                    }
                    Err(()) => {
                        this.store_ready = false;
                        crate::feedback::error(t(cx, "tools.crypto.store_error"), cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.store_ready {
            crate::feedback::error(t(cx, "tools.crypto.store_error"), cx);
            return;
        }
        let alias = self.alias.read(cx).value().trim().to_owned();
        if alias.is_empty()
            || alias.len() > 128
            || (self.profiles.len() >= 100 && !self.profiles.iter().any(|p| p.alias == alias))
        {
            crate::feedback::error(t(cx, "tools.crypto.alias_error"), cx);
            return;
        }
        let profile = Profile {
            alias: alias.clone(),
            settings: self.snapshot(cx),
            saved_at: Some(chrono::Utc::now().timestamp()),
        };
        let mut profiles = self.profiles.clone();
        if let Some(i) = profiles.iter().position(|p| p.alias == alias) {
            profiles[i] = profile;
        } else {
            profiles.push(profile);
        }
        let owner = cx.entity().downgrade();
        let persist = move |_: &mut Window, cx: &mut App| {
            let owner = owner.clone();
            let profiles = profiles.clone();
            persist_profiles(owner, profiles, cx);
        };
        if self.profiles.iter().any(|p| p.alias == alias) {
            crate::feedback::confirm(
                t(cx, "tools.crypto.replace"),
                t(cx, "tools.crypto.replace_hint"),
                window,
                cx,
                persist,
            );
        } else {
            persist(window, cx);
        }
    }
    fn delete(&mut self, alias: String, window: &mut Window, cx: &mut Context<Self>) {
        if !self.store_ready {
            return;
        }
        if !self.profiles.iter().any(|p| p.alias == alias) {
            return;
        }
        let profiles: Vec<Profile> = self
            .profiles
            .iter()
            .filter(|p| p.alias != alias)
            .cloned()
            .collect();
        let owner = cx.entity().downgrade();
        crate::feedback::confirm(
            t(cx, "tools.crypto.delete"),
            t(cx, "tools.crypto.delete_hint"),
            window,
            cx,
            move |_, cx| persist_profiles(owner.clone(), profiles.clone(), cx),
        );
    }
    fn run(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let s = self.snapshot(cx);
        let input = self.input.read(cx).value().to_string();
        let decrypt = self.decrypt;
        let frozen = s.clone();
        let source = input.clone();
        self.revision += 1;
        let revision = self.revision;
        self.busy = true;
        self.output.update(cx, |s, cx| s.set_value("", window, cx));
        cx.spawn_in(window, async move |owner, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { crypto::run(&s, &input, decrypt) })
                .await;
            let _ = owner.update_in(cx, |this, window, cx| {
                if this.revision != revision {
                    return;
                }
                this.busy = false;
                if this.snapshot(cx) != frozen
                    || this.input.read(cx).value().as_ref() != source
                    || this.decrypt != decrypt
                {
                    cx.notify();
                    return;
                }
                match result {
                    Ok(value) => this
                        .output
                        .update(cx, |s, cx| s.set_value(value, window, cx)),
                    Err(_) => crate::feedback::error(t(cx, "tools.crypto.invalid"), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }
    fn choice(
        &self,
        id: &'static str,
        value: String,
        choices: &'static [&'static str],
        set: fn(&mut Self, &str),
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let owner = cx.entity().downgrade();
        Button::new(id)
            .small()
            .label(value)
            .dropdown_menu(move |mut menu, _, _| {
                for &value in choices {
                    let owner = owner.clone();
                    menu = menu.item(PopupMenuItem::new(value).on_click(move |_, _, cx| {
                        let _ = owner.update(cx, |this, cx| {
                            set(this, value);
                            cx.notify();
                        });
                    }));
                }
                menu
            })
    }
}
impl CryptoTool {
    fn editor(
        &self,
        field: &Entity<InputState>,
        label: &'static str,
        id: usize,
        cx: &Context<Self>,
    ) -> Div {
        let clear = field.clone();
        div()
            .v_flex()
            .size_full()
            .min_h_0()
            .min_w_0()
            .child(div().h_flex().justify_between().child(t(cx, label)).when(
                !field.read(cx).value().is_empty(),
                |bar| {
                    bar.child(
                        Button::new(("crypto-clear", id))
                            .small()
                            .ghost()
                            .icon(IconName::Close)
                            .label(t(cx, "tools.crypto.clear"))
                            .on_click(move |_, window, cx| {
                                clear.update(cx, |input, cx| {
                                    let end = input.value().encode_utf16().count();
                                    input.replace_text_in_range(Some(0..end), "", window, cx);
                                })
                            }),
                    )
                },
            ))
            .child(Input::new(field).cleanable(false).w_full().h_full())
    }
    fn apply_profile(&mut self, p: &Profile, window: &mut Window, cx: &mut Context<Self>) {
        self.key
            .update(cx, |s, cx| s.set_value(p.settings.key.clone(), window, cx));
        self.iv
            .update(cx, |s, cx| s.set_value(p.settings.iv.clone(), window, cx));
        self.alias
            .update(cx, |s, cx| s.set_value(p.alias.clone(), window, cx));
        self.editing_alias = false;
        self.settings = p.settings.clone();
        self.settings.key.clear();
        self.settings.iv.clear();
        cx.notify();
    }
}
impl Render for CryptoTool {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        use gpui_component::{
            menu::ContextMenuExt,
            resizable::{h_resizable, resizable_panel},
        };
        self.load(cx);
        let controls = div()
            .h_flex()
            .gap_2()
            .children(["AES", "DES"].into_iter().enumerate().map(|(i, a)| {
                Button::new(("crypto-alg", i))
                    .label(a)
                    .selected(self.settings.algorithm == a)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.settings.algorithm = a.into();
                        if a == "DES" && ["CTS", "GCM"].contains(&this.settings.mode.as_str()) {
                            this.settings.mode = "CBC".into();
                        }
                        cx.notify();
                    }))
            }))
            .child(if self.editing_alias {
                Input::new(&self.alias)
                    .cleanable(true)
                    .w(px(230.))
                    .into_any_element()
            } else {
                div()
                    .max_w(px(230.))
                    .truncate()
                    .font_semibold()
                    .child(if self.alias.read(cx).value().trim().is_empty() {
                        t(cx, "tools.crypto.unnamed")
                    } else {
                        self.alias.read(cx).value()
                    })
                    .into_any_element()
            })
            .child(
                Button::new("crypto-edit-alias")
                    .ghost()
                    .icon(if self.editing_alias {
                        gpui_component::Icon::new(IconName::Check)
                    } else {
                        gpui_component::Icon::default().path("icons/note-edit-mode.svg")
                    })
                    .tooltip(t(
                        cx,
                        if self.editing_alias {
                            "tools.crypto.finish_alias"
                        } else {
                            "tools.crypto.edit_alias"
                        },
                    ))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.editing_alias = !this.editing_alias;
                        if this.editing_alias {
                            this.alias.update(cx, |s, cx| s.focus(window, cx));
                        }
                        cx.notify();
                    })),
            )
            .child(div().flex_1())
            .children(
                [
                    (false, "tools.crypto.encrypt"),
                    (true, "tools.crypto.decrypt"),
                ]
                .into_iter()
                .map(|(d, label)| {
                    Button::new(("crypto-direction", usize::from(d)))
                        .label(t(cx, label))
                        .selected(self.decrypt == d)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.decrypt = d;
                            cx.notify();
                        }))
                }),
            );
        let keys = div()
            .h_flex()
            .gap_2()
            .flex_wrap()
            .child(t(cx, "tools.crypto.key"))
            .child(
                Input::new(&self.key)
                    .cleanable(true)
                    .flex_1()
                    .min_w(px(100.)),
            )
            .child(self.choice(
                "crypto-key-format",
                if self.settings.key_hex { "Hex" } else { "Text" }.into(),
                &["Text", "Hex"],
                |this, v| this.settings.key_hex = v == "Hex",
                cx,
            ))
            .when(self.settings.mode != "ECB", |row| {
                row.child(if self.settings.mode == "GCM" {
                    "Nonce"
                } else {
                    "IV"
                })
                .child(
                    Input::new(&self.iv)
                        .cleanable(true)
                        .flex_1()
                        .min_w(px(100.)),
                )
                .child(self.choice(
                    "crypto-iv-format",
                    if self.settings.iv_hex { "Hex" } else { "Text" }.into(),
                    &["Text", "Hex"],
                    |this, v| this.settings.iv_hex = v == "Hex",
                    cx,
                ))
            });
        let params = div()
            .h_flex()
            .gap_2()
            .flex_wrap()
            .child(self.choice(
                "crypto-mode",
                self.settings.mode.clone(),
                if self.settings.algorithm == "DES" {
                    &["CBC", "ECB", "CFB", "OFB", "CTR"]
                } else {
                    &["CBC", "ECB", "CFB", "OFB", "CTR", "CTS", "GCM"]
                },
                |this, v| this.settings.mode = v.into(),
                cx,
            ))
            .when(["CBC", "ECB"].contains(&self.settings.mode.as_str()), |r| {
                r.child(self.choice(
                    "crypto-pad",
                    self.settings.padding.clone(),
                    &["PKCS7", "None", "Zeros", "ANSI X9.23", "ISO10126"],
                    |this, v| this.settings.padding = v.into(),
                    cx,
                ))
            })
            .when(self.settings.algorithm == "AES", |r| {
                r.child(self.choice(
                    "crypto-bits",
                    format!("{} bit", self.settings.bits),
                    &["128", "192", "256"],
                    |this, v| this.settings.bits = v.parse().unwrap_or(128),
                    cx,
                ))
            })
            .child(t(cx, "tools.crypto.encoding"))
            .child(self.choice(
                "crypto-charset",
                if self.settings.gbk { "GBK" } else { "UTF-8" }.into(),
                &["UTF-8", "GBK"],
                |this, v| this.settings.gbk = v == "GBK",
                cx,
            ))
            .child(t(cx, "tools.crypto.cipher_format"))
            .child(self.choice(
                "crypto-output",
                if self.settings.hex { "Hex" } else { "Base64" }.into(),
                &["Base64", "Hex"],
                |this, v| this.settings.hex = v == "Hex",
                cx,
            ))
            .child(div().flex_1())
            .child(
                Button::new("crypto-copy")
                    .icon(IconName::Copy)
                    .label(t(cx, "tools.copy"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        copy_tool_text(this.output.read(cx).value().to_string(), cx)
                    })),
            )
            .child(
                Button::new("crypto-run")
                    .primary()
                    .disabled(self.busy)
                    .label(t(
                        cx,
                        if self.decrypt {
                            "tools.crypto.decrypt"
                        } else {
                            "tools.crypto.encrypt"
                        },
                    ))
                    .on_click(cx.listener(|this, _, window, cx| this.run(window, cx))),
            );
        let content = div()
            .v_flex()
            .size_full()
            .min_h_0()
            .gap_3()
            .p_3()
            .child(controls)
            .child(keys)
            .child(params)
            .child(
                div().flex_1().min_h_0().child(
                    h_resizable("crypto-editors")
                        .child(resizable_panel().child(self.editor(
                            &self.input,
                            "tools.input",
                            0,
                            cx,
                        )))
                        .child(resizable_panel().child(self.editor(
                            &self.output,
                            "tools.result",
                            1,
                            cx,
                        ))),
                ),
            );
        let mut list = div()
            .id("crypto-profile-list")
            .v_flex()
            .gap_2()
            .flex_1()
            .min_h_0()
            .track_scroll(&self.profile_scroll)
            .overflow_y_scroll();
        let mut profiles = self.profiles.clone();
        let filter = self.filter.read(cx).value().trim().to_lowercase();
        profiles.retain(|p| {
            format!(
                "{} {} {} {} {}",
                p.alias, p.settings.algorithm, p.settings.mode, p.settings.padding, p.settings.bits
            )
            .to_lowercase()
            .contains(&filter)
        });
        profiles.sort_by(|a, b| b.saved_at.cmp(&a.saved_at).then(a.alias.cmp(&b.alias)));
        let mut group = String::new();
        for (i, p) in profiles.into_iter().enumerate() {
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
            let selected = self.alias.read(cx).value().as_ref() == p.alias;
            let owner = cx.entity().downgrade();
            let alias = p.alias.clone();
            let item = p.clone();
            list = list.child(
                div()
                    .id(("crypto-profile", i))
                    .rounded_md()
                    .p_2()
                    .cursor_pointer()
                    .when(selected, |d| d.bg(cx.theme().primary.opacity(0.14)))
                    .child(div().font_semibold().truncate().child(p.alias.clone()))
                    .child(
                        div()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child(format!(
                                "{} · {} · {} · {}bit",
                                p.settings.algorithm,
                                p.settings.mode,
                                if ["CBC", "ECB"].contains(&p.settings.mode.as_str()) {
                                    p.settings.padding.as_str()
                                } else {
                                    "None"
                                },
                                if p.settings.algorithm == "DES" {
                                    64
                                } else {
                                    p.settings.bits
                                }
                            )),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, window, cx| {
                            this.apply_profile(&item, window, cx)
                        }),
                    )
                    .context_menu(move |menu, _, cx| {
                        let owner = owner.clone();
                        let alias = alias.clone();
                        menu.item(PopupMenuItem::new(t(cx, "tools.crypto.delete")).on_click(
                            move |_, window, cx| {
                                let _ = owner
                                    .update(cx, |this, cx| this.delete(alias.clone(), window, cx));
                            },
                        ))
                    }),
            );
        }
        let sidebar = div()
            .v_flex()
            .w_full()
            .h(px(
                (f32::from(window.viewport_size().height) - 145.).max(300.)
            ))
            .min_h_0()
            .p_2()
            .gap_2()
            .child(t(cx, "tools.crypto.saved_profiles"))
            .child(
                div()
                    .h_flex()
                    .gap_2()
                    .child(
                        Button::new("crypto-new")
                            .icon(IconName::Plus)
                            .label(t(cx, "tools.crypto.new"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.editing_alias = true;
                                this.settings = Settings::default();
                                this.key.update(cx, |s, cx| s.set_value("", window, cx));
                                this.iv.update(cx, |s, cx| s.set_value("", window, cx));
                                this.alias.update(cx, |s, cx| s.set_value("", window, cx));
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("crypto-save")
                            .icon(IconName::Check)
                            .label(t(cx, "tools.crypto.save"))
                            .disabled(!self.store_ready)
                            .on_click(cx.listener(|this, _, window, cx| this.save(window, cx))),
                    ),
            )
            .child(Input::new(&self.filter).cleanable(true).w_full())
            .child(list);
        h_resizable("crypto-workbench")
            .child(resizable_panel().child(content))
            .child(
                resizable_panel()
                    .size(px(260.))
                    .size_range(px(190.)..px(440.))
                    .child(sidebar),
            )
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn saved_profiles_are_encrypted_and_roundtrip_in_database() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("crypto-profiles-unused.json");
        let profiles = vec![Profile {
            alias: "owned fixture".into(),
            saved_at: None,
            settings: Settings {
                key: "owned test secret".into(),
                iv: "owned test offset".into(),
                ..Default::default()
            },
        }];
        let text = serde_json::to_string(&profiles).unwrap();
        let blob = password_protection::protect_document(SLOT, &text).unwrap();
        crate::app_store::save(&path, "crypto-profiles", &blob, 1024 * 1024).unwrap();
        let restored: Vec<u8> =
            crate::app_store::load(&path, "crypto-profiles", 1024 * 1024, |_| true).unwrap();
        assert!(password_protection::unprotect_document(SLOT, &restored).unwrap() == text);
        let db = std::fs::read(path.with_file_name("connections.db")).unwrap();
        assert!(
            !db.windows(b"owned test secret".len())
                .any(|w| w == b"owned test secret")
        );
        assert!(!path.exists());
    }
}
