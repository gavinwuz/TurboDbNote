use super::*;
use turbodbn_services::utilities::sign_parameters as parser;
pub(crate) struct Row {
    pub(crate) enabled: bool,
    pub(crate) name: Entity<InputState>,
    pub(crate) value: Entity<InputState>,
    pub(crate) kind: String,
    _subs: Vec<Subscription>,
}
fn finish_parameter_dialog(
    owner: WeakEntity<Tools>,
    rows: Vec<parser::Parameter>,
    append: bool,
    window: &mut Window,
    cx: &mut App,
) {
    let handle = window.window_handle();
    window.close_dialog(cx);
    cx.defer(move |cx| {
        let _ = handle.update(cx, |_, window, cx| {
            let _ = owner.update(cx, |this, cx| {
                this.apply_sign_parameters(rows, append, window, cx)
            });
        });
    });
}
impl Tools {
    pub(crate) fn sign_row(
        &self,
        p: parser::Parameter,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Row {
        let name = cx.new(|cx| InputState::new(window, cx).default_value(p.name));
        let value = cx.new(|cx| InputState::new(window, cx).default_value(p.value));
        let subs = [&name, &value]
            .into_iter()
            .map(|field| {
                cx.subscribe(field, |this, _, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        this.sign_parameters_dirty = true;
                        this.sign_status = None;
                        this.sign_comparison = None;
                        let output = this.sign_output.clone();
                        let handle = this.window;
                        cx.defer(move |cx| {
                            let _ = handle.update(cx, |_, window, cx| {
                                output.update(cx, |s, cx| s.set_value("", window, cx))
                            });
                        });
                        let handle = this.window;
                        let owner = cx.entity().downgrade();
                        cx.defer(move |cx| {
                            let _ = handle.update(cx, |_, window, cx| {
                                let _ =
                                    owner.update(cx, |this, cx| this.sync_sign_source(window, cx));
                            });
                        });
                        cx.notify();
                    }
                })
            })
            .collect();
        Row {
            enabled: p.kind != "file",
            name,
            value,
            kind: p.kind,
            _subs: subs,
        }
    }
    fn sync_sign_source(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let original = self.sign_url.read(cx).value().to_string();
        if !self
            .sign_extracted
            .as_ref()
            .is_some_and(|(kind, text)| kind == self.sign_source && text == &original)
        {
            return;
        }
        let rows: Vec<_> = self
            .sign_params
            .iter()
            .map(|row| parser::Parameter {
                name: row.name.read(cx).value().to_string(),
                kind: row.kind.clone(),
                value: row.value.read(cx).value().to_string(),
            })
            .collect();
        if let Ok(text) = parser::sync_values(self.sign_source, &original, &rows) {
            self.sign_url
                .update(cx, |input, cx| input.set_value(text.clone(), window, cx));
            self.sign_extracted = Some((self.sign_source.into(), text));
        }
    }
    fn apply_sign_parameters(
        &mut self,
        rows: Vec<parser::Parameter>,
        append: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if append && self.sign_params.len() + rows.len() > 512 {
            crate::feedback::error(t(cx, "tools.limit"), cx);
            return;
        }
        if rows.is_empty() {
            return;
        }
        if !append
            && self.sign_params.len() == rows.len()
            && self.sign_params.iter().zip(&rows).all(|(old, new)| {
                old.name.read(cx).value().as_ref() == new.name
                    && old.value.read(cx).value().as_ref() == new.value
                    && old.kind == new.kind
            })
        {
            self.sign_extracted = Some((
                self.sign_source.into(),
                self.sign_url.read(cx).value().to_string(),
            ));
            cx.notify();
            return;
        }
        if !append {
            let old = std::mem::take(&mut self.sign_params);
            cx.defer(move |_| drop(old));
        }
        for p in rows {
            if self.sign_params.len() >= 512 {
                break;
            }
            let row = self.sign_row(p, window, cx);
            self.sign_params.push(row);
        }
        self.sign_parameters_dirty = false;
        self.sign_extracted = Some((
            self.sign_source.into(),
            self.sign_url.read(cx).value().to_string(),
        ));
        self.sign_output
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.sign_status = None;
        self.sign_comparison = None;
        cx.notify();
    }
    pub(super) fn extract_sign_parameters(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.sign_url.read(cx).value().trim().is_empty() {
            crate::feedback::error(t(cx, "tools.sign_extract.empty"), cx);
            return;
        }
        let rows = match parser::extract(self.sign_source, &self.sign_url.read(cx).value()) {
            Ok(rows) => rows,
            Err(error) => {
                crate::feedback::error(crate::locale::message(cx, &error), cx);
                return;
            }
        };
        if self.sign_params.is_empty() || !self.sign_parameters_dirty {
            let owner = cx.entity().downgrade();
            let handle = window.window_handle();
            cx.defer(move |cx| {
                let _ = handle.update(cx, |_, window, cx| {
                    let _ = owner.update(cx, |this, cx| {
                        this.apply_sign_parameters(rows, false, window, cx)
                    });
                });
            });
            return;
        }
        let owner = cx.entity().downgrade();
        window.open_dialog(cx, move |dialog, _, cx| {
            let replace = owner.clone();
            let append = owner.clone();
            let rows1 = rows.clone();
            let rows2 = rows.clone();
            dialog
                .title(t(cx, "tools.sign_extract.replace_title"))
                .child(t(cx, "tools.sign_extract.replace_hint"))
                .footer(move |_, _, _, cx| {
                    let replace = replace.clone();
                    let append = append.clone();
                    let rows1 = rows1.clone();
                    let rows2 = rows2.clone();
                    vec![
                        crate::feedback::footer_actions()
                            .child(crate::feedback::close_button(cx))
                            .child(
                                Button::new("append-sign-parameters")
                                    .label(t(cx, "tools.sign_extract.append"))
                                    .on_click(move |_, window, cx| {
                                        finish_parameter_dialog(
                                            append.clone(),
                                            rows2.clone(),
                                            true,
                                            window,
                                            cx,
                                        );
                                    }),
                            )
                            .child(
                                Button::new("replace-sign-parameters")
                                    .primary()
                                    .label(t(cx, "tools.sign_extract.replace"))
                                    .on_click(move |_, window, cx| {
                                        finish_parameter_dialog(
                                            replace.clone(),
                                            rows1.clone(),
                                            false,
                                            window,
                                            cx,
                                        );
                                    }),
                            )
                            .into_any_element(),
                    ]
                })
        });
    }
    fn edit_sign_parameter_csv(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rows = if self.sign_params.is_empty() {
            parser::extract(self.sign_source, &self.sign_url.read(cx).value()).unwrap_or_default()
        } else {
            self.sign_params
                .iter()
                .map(|p| parser::Parameter {
                    name: p.name.read(cx).value().to_string(),
                    kind: p.kind.clone(),
                    value: p.value.read(cx).value().to_string(),
                })
                .collect()
        };
        let text = parser::csv(&rows, false).unwrap_or_default();
        let editor = crate::http_tool::bulk::create_editor(text, window, cx);
        let owner = cx.entity().downgrade();
        window.open_dialog(cx, move |dialog, window, cx| {
            let editor = editor.clone();
            let owner = owner.clone();
            dialog
                .title(t(cx, "tools.http.bulk"))
                .w((window.viewport_size().width - px(48.)).min(px(980.)))
                .child(editor.clone())
                .footer(move |_, _, _, cx| {
                    let editor = editor.clone();
                    let owner = owner.clone();
                    vec![
                        crate::feedback::footer_actions()
                            .child(crate::feedback::close_button(cx))
                            .child(
                                Button::new("apply-sign-bulk")
                                    .primary()
                                    .label(t(cx, "feedback.confirm"))
                                    .on_click(move |_, window, cx| {
                                        let rows = match editor.read(cx).rows.clone() {
                                            Ok(rows) => rows,
                                            Err(_) => {
                                                crate::feedback::error(
                                                    t(cx, "tools.sign_extract.invalid"),
                                                    cx,
                                                );
                                                return;
                                            }
                                        };
                                        if rows.is_empty() {
                                            crate::feedback::error(
                                                t(cx, "tools.sign_extract.empty"),
                                                cx,
                                            );
                                            return;
                                        }
                                        let rows = rows
                                            .into_iter()
                                            .map(|(name, kind, value)| parser::Parameter {
                                                name,
                                                kind,
                                                value,
                                            })
                                            .collect::<Vec<_>>();
                                        let text = match parser::csv(&rows, false) {
                                            Ok(v) => v,
                                            Err(_) => return,
                                        };
                                        let owner = owner.clone();
                                        let handle = window.window_handle();
                                        window.close_dialog(cx);
                                        cx.defer(move |cx| {
                                            let _ = handle.update(cx, |_, window, cx| {
                                                let _ = owner.update(cx, |this, cx| {
                                                    this.sign_source = "CSV";
                                                    this.sign_url.update(cx, |input, cx| {
                                                        input.set_value(text, window, cx)
                                                    });
                                                    this.apply_sign_parameters(
                                                        rows, false, window, cx,
                                                    );
                                                });
                                            });
                                        });
                                    }),
                            )
                            .into_any_element(),
                    ]
                })
        });
    }
    pub(super) fn selected_sign_parameters(&self, cx: &App) -> Vec<parser::Parameter> {
        self.sign_params
            .iter()
            .filter(|p| p.enabled)
            .map(|p| parser::Parameter {
                name: p.name.read(cx).value().to_string(),
                kind: p.kind.clone(),
                value: p.value.read(cx).value().to_string(),
            })
            .collect()
    }
    pub(super) fn sign_parameter_ui(&self, cx: &Context<Self>) -> (Div, Div) {
        use gpui_component::checkbox::Checkbox;
        let owner = cx.entity().downgrade();
        let toolbar = div()
            .h_flex()
            .gap_2()
            .child(
                Button::new("sign-source")
                    .small()
                    .label(self.sign_source)
                    .dropdown_menu(move |mut menu, _, _| {
                        for source in ["URL", "JSON", "Form-data", "x-www-form-urlencoded", "CSV"] {
                            let owner = owner.clone();
                            menu = menu.item(PopupMenuItem::new(source).on_click(
                                move |_, window, cx| {
                                    let _ = owner.update(cx, |this, cx| {
                                        this.sign_output
                                            .update(cx, |s, cx| s.set_value("", window, cx));
                                        this.sign_comparison = None;
                                        this.sign_source = source;
                                        this.sign_status = None;
                                        cx.notify();
                                    });
                                },
                            ));
                        }
                        menu
                    }),
            )
            .child(
                Button::new("bulk-sign-parameters")
                    .small()
                    .label(t(cx, "tools.http.bulk"))
                    .on_click(
                        cx.listener(|this, _, window, cx| this.edit_sign_parameter_csv(window, cx)),
                    ),
            );
        let width = self.sign_parameter_width;
        let column = px(((width - 136.) / 2.).max(60.));
        let measure_owner = cx.entity().downgrade();
        let measure = gpui::canvas(
            move |bounds, _, cx| {
                let width = f32::from(bounds.size.width);
                let height = f32::from(bounds.size.height);
                let owner = measure_owner.clone();
                cx.defer(move |cx| {
                    let _ = owner.update(cx, |this, cx| {
                        if width > 160.
                            && ((this.sign_parameter_width - width).abs() > 1.
                                || (this.sign_parameter_height - height).abs() > 1.)
                        {
                            this.sign_parameter_height = height;
                            this.sign_parameter_width = width;
                            cx.notify();
                        }
                    });
                });
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full();
        let mut list = div()
            .id("sign-parameter-scroll")
            .v_flex()
            .w(px(width))
            .h(px(self.sign_parameter_height.max(80.)))
            .pr_4()
            .track_scroll(&self.sign_parameter_scroll)
            .overflow_y_scroll();
        let header = div()
            .h_flex()
            .pr_4()
            .gap_2()
            .child(div().w(px(16.)))
            .child(div().w(column).child(t(cx, "tools.sign_extract.name")))
            .child(div().w(px(80.)).child(t(cx, "tools.sign_extract.type")))
            .child(div().w(column).child(t(cx, "tools.sign_extract.value")));
        for (i, p) in self.sign_params.iter().enumerate() {
            list = list.child(
                div()
                    .h_flex()
                    .w(px((width - 16.).max(240.)))
                    .gap_2()
                    .py_1()
                    .child(
                        Checkbox::new(("sign-param-enabled", i))
                            .checked(p.enabled)
                            .on_click(cx.listener(move |this, checked, window, cx| {
                                if let Some(p) = this.sign_params.get_mut(i) {
                                    p.enabled = *checked;
                                    this.sign_parameters_dirty = true;
                                }
                                this.sign_output
                                    .update(cx, |s, cx| s.set_value("", window, cx));
                                cx.notify();
                            })),
                    )
                    .child(
                        Input::new(&p.name)
                            .cleanable(true)
                            .w(column)
                            .flex_shrink_0(),
                    )
                    .child(div().w(px(80.)).child(p.kind.clone()))
                    .child(
                        Input::new(&p.value)
                            .cleanable(true)
                            .w(column)
                            .flex_shrink_0(),
                    ),
            );
        }
        let scroll = div()
            .relative()
            .w_full()
            .flex_1()
            .min_h_0()
            .child(measure)
            .child(list)
            .child(
                div()
                    .absolute()
                    .top_0()
                    .right_0()
                    .bottom_0()
                    .w(px(14.))
                    .child(
                        gpui_component::scroll::Scrollbar::vertical(&self.sign_parameter_scroll)
                            .scrollbar_show(gpui_component::scroll::ScrollbarShow::Always),
                    ),
            );
        let parameter_grid = div()
            .v_flex()
            .size_full()
            .min_h_0()
            .gap_1()
            .child(header)
            .child(scroll);
        let table = div()
            .v_flex()
            .size_full()
            .min_h_0()
            .gap_2()
            .when(
                self.sign_extracted.as_ref().is_some_and(|(source, input)| {
                    source != self.sign_source || input != self.sign_url.read(cx).value().as_ref()
                }),
                |el| {
                    el.child(
                        div()
                            .text_sm()
                            .text_color(cx.theme().warning)
                            .child(t(cx, "tools.sign_extract.stale")),
                    )
                },
            )
            .when(!self.sign_params.is_empty(), |el| el.child(parameter_grid));
        (toolbar, table)
    }
}
