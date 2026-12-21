use super::*;
use engine::generate::{self, IdFormat, SignComparison, SignError};
use gpui_component::checkbox::Checkbox;

pub(super) struct Generator {
    password: bool,
    count: Entity<InputState>,
    length: Entity<InputState>,
    excluded: Entity<InputState>,
    uppercase: bool,
    output: Entity<InputState>,
    groups: [bool; 4],
    format: IdFormat,
    status: Option<&'static str>,
}

impl Generator {
    pub(super) fn new(password: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self {
            password,
            count: cx.new(|cx| InputState::new(window, cx).default_value("10")),
            length: cx.new(|cx| InputState::new(window, cx).default_value("20")),
            output: cx.new(|cx| InputState::new(window, cx).multi_line(true)),
            excluded: cx.new(|cx| InputState::new(window, cx)),
            uppercase: false,
            groups: [true; 4],
            format: IdFormat::Uuid,
            status: None,
        }
    }

    fn generate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let count = self.count.read(cx).value().trim().parse().unwrap_or(0);
        let result = if self.password {
            let length = self.length.read(cx).value().trim().parse().unwrap_or(0);
            generate::generate_passwords(
                length,
                count,
                self.groups,
                &self.excluded.read(cx).value(),
            )
        } else {
            generate::generate_ids(self.format, count, self.uppercase)
        };
        self.status = result.as_ref().err().copied();
        self.output.update(cx, |output, cx| {
            output.set_value(result.unwrap_or_default(), window, cx)
        });
        cx.notify();
    }
}

fn id_label(format: IdFormat) -> &'static str {
    match format {
        IdFormat::Uuid => "tools.id_uuid",
        IdFormat::CompactUuid => "tools.id_compact",
        IdFormat::ObjectId => "tools.id_object",
    }
}

impl Render for Generator {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let owner = cx.entity().downgrade();
        let output = self.output.clone();
        let number = |label, field| {
            div()
                .h_flex()
                .gap_2()
                .child(t(cx, label))
                .child(Input::new(field).small().cleanable(true).w(px(72.)))
        };
        let result_length = self.output.read(cx).value().lines().next().map(str::len);
        div()
            .v_flex()
            .size_full()
            .min_h_0()
            .gap_2()
            .p_3()
            .child(
                div()
                    .h_flex()
                    .gap_3()
                    .flex_wrap()
                    .when(self.password, |bar| {
                        bar.child(number("tools.password_length", &self.length))
                    })
                    .when(!self.password, |bar| {
                        bar.child(
                            Button::new("id-format")
                                .small()
                                .label(t(cx, id_label(self.format)))
                                .dropdown_menu(move |mut menu, _, cx| {
                                    for format in
                                        [IdFormat::Uuid, IdFormat::CompactUuid, IdFormat::ObjectId]
                                    {
                                        let owner = owner.clone();
                                        menu = menu.item(
                                            PopupMenuItem::new(t(cx, id_label(format))).on_click(
                                                move |_, _, cx| {
                                                    let _ = owner.update(cx, |this, cx| {
                                                        this.format = format;
                                                        cx.notify();
                                                    });
                                                },
                                            ),
                                        );
                                    }
                                    menu
                                }),
                        )
                    })
                    .when(!self.password && self.format != IdFormat::ObjectId, |bar| {
                        bar.child(
                            Checkbox::new("uppercase-uuid")
                                .label(t(cx, "tools.id_uppercase"))
                                .checked(self.uppercase)
                                .on_click(cx.listener(|this, checked, _, cx| {
                                    this.uppercase = *checked;
                                    cx.notify();
                                })),
                        )
                    })
                    .child(number("tools.generator_count", &self.count))
                    .child(
                        Button::new("generate-values")
                            .small()
                            .primary()
                            .icon(IconName::Plus)
                            .label(t(cx, "tools.generate"))
                            .on_click(cx.listener(|this, _, window, cx| this.generate(window, cx))),
                    ),
            )
            .when(self.password, |body| {
                body.child(
                    div().h_flex().gap_3().flex_wrap().children(
                        [
                            "tools.password_upper",
                            "tools.password_lower",
                            "tools.password_digits",
                            "tools.password_special",
                        ]
                        .into_iter()
                        .enumerate()
                        .map(|(index, label)| {
                            Checkbox::new(("password-character-group", index))
                                .label(t(cx, label))
                                .checked(self.groups[index])
                                .on_click(cx.listener(move |this, checked, _, cx| {
                                    this.groups[index] = *checked;
                                    cx.notify();
                                }))
                        }),
                    ),
                )
            })
            .when(self.password && self.groups[3], |body| {
                body.child(
                    div()
                        .h_flex()
                        .gap_2()
                        .flex_wrap()
                        .child(t(cx, "tools.password_exclude"))
                        .child(
                            Input::new(&self.excluded)
                                .small()
                                .cleanable(true)
                                .w(px(200.)),
                        ),
                )
            })
            .when_some(self.status, |body, status| {
                body.child(
                    div()
                        .text_sm()
                        .text_color(cx.theme().danger)
                        .child(t(cx, status)),
                )
            })
            .child(
                div()
                    .h_flex()
                    .justify_between()
                    .child(
                        div()
                            .h_flex()
                            .gap_2()
                            .child(div().font_semibold().child(t(cx, "tools.result")))
                            .when_some(result_length.filter(|_| !self.password), |bar, length| {
                                bar.child(
                                    div()
                                        .text_sm()
                                        .text_color(cx.theme().muted_foreground)
                                        .child(crate::locale::tr(
                                            cx,
                                            "tools.id_result_length",
                                            &[("length", &length.to_string())],
                                        )),
                                )
                            }),
                    )
                    .child(
                        Button::new("copy-generated-values")
                            .small()
                            .ghost()
                            .icon(IconName::Copy)
                            .label(t(cx, "tools.copy"))
                            .disabled(self.output.read(cx).value().is_empty())
                            .on_click(move |_, _, cx| {
                                copy_tool_text(output.read(cx).value().to_string(), cx)
                            }),
                    ),
            )
            .child(
                div().flex_1().min_h_0().child(
                    Input::new(&self.output)
                        .disabled(true)
                        .size_full()
                        .font_family(cx.theme().mono_font_family.clone()),
                ),
            )
    }
}

pub(crate) fn sign_error(error: &SignError, cx: &App) -> SharedString {
    match error {
        SignError::InvalidRule => crate::locale::tr(
            cx,
            "tools.sign_invalid_rule",
            &[("example", "MD5(a+b+{signKey})")],
        ),
        SignError::InvalidQuery => t(cx, "tools.sign_invalid_query"),
        SignError::MissingKey => t(cx, "tools.sign_missing_key"),
        SignError::Limit => t(cx, "tools.limit"),
        SignError::MissingParameter(name) => {
            crate::locale::tr(cx, "tools.sign_missing_parameter", &[("name", name)])
        }
        SignError::AmbiguousParameter(name) => {
            crate::locale::tr(cx, "tools.sign_ambiguous_parameter", &[("name", name)])
        }
    }
}

impl Tools {
    fn append_sign_parameter(
        &mut self,
        parameter: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let rule = self.sign_rule.read(cx).value();
        let text = rule.trim();
        let updated = if text.is_empty() {
            format!("MD5({parameter})")
        } else if let Some((algorithm, fields)) = text.split_once('(')
            && engine::HASH_ALGORITHMS.contains(
                &algorithm
                    .trim()
                    .to_ascii_uppercase()
                    .replace('-', "")
                    .as_str(),
            )
        {
            let fields = fields
                .strip_suffix(')')
                .unwrap_or(fields)
                .trim()
                .trim_end_matches('+')
                .trim_end();
            if fields.is_empty() {
                format!("{algorithm}({parameter})")
            } else {
                format!("{algorithm}({fields}+{parameter})")
            }
        } else {
            self.sign_status = Some(crate::locale::tr(
                cx,
                "tools.sign_invalid_rule",
                &[("example", "MD5(a+b+{signKey})")],
            ));
            cx.notify();
            return;
        };
        self.sign_rule
            .update(cx, |input, cx| input.set_value(updated, window, cx));
    }

    fn calculate_signature(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.sign_extracted.as_ref().is_some_and(|(source, input)| {
            source != self.sign_source || input != self.sign_url.read(cx).value().as_ref()
        }) {
            self.sign_status = None;
            self.sign_comparison = None;
            self.sign_output
                .update(cx, |s, cx| s.set_value("", window, cx));
            cx.notify();
            return;
        }
        let fields = if self.sign_extracted.is_some() {
            self.selected_sign_parameters(cx)
        } else {
            match turbodbn_services::utilities::sign_parameters::extract(
                self.sign_source,
                &self.sign_url.read(cx).value(),
            ) {
                Ok(rows) => rows,
                Err(_) => {
                    self.sign_status = Some(t(cx, "tools.sign_extract.invalid"));
                    cx.notify();
                    return;
                }
            }
        };
        if fields.iter().any(|p| p.kind == "file") {
            self.sign_status = Some(t(cx, "tools.sign_extract.file_readonly"));
            self.sign_output
                .update(cx, |s, cx| s.set_value("", window, cx));
            cx.notify();
            return;
        }
        let rule = self.sign_rule.read(cx).value();
        let key = self.sign_key.read(cx).value();
        let result = generate::sign_fields(
            fields
                .into_iter()
                .filter(|p| p.kind != "file")
                .map(|p| (p.name, p.value)),
            &rule,
            &key,
        );
        self.sign_status = result.as_ref().err().map(|error| sign_error(error, cx));
        let digest = result.map(|signature| {
            self.sign_comparison = Some(signature.comparison);
            signature.digest
        });
        if digest.is_err() {
            self.sign_comparison = None;
        }
        self.sign_output.update(cx, |output, cx| {
            output.set_value(digest.unwrap_or_default(), window, cx)
        });
        cx.notify();
    }

    pub(super) fn render_signing(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let output = self.sign_output.clone();
        let parameters = if self.sign_extracted.is_some() {
            self.selected_sign_parameters(cx)
                .into_iter()
                .filter(|p| p.kind != "file")
                .map(|p| p.name)
                .collect()
        } else {
            generate::parameter_names(&self.sign_url.read(cx).value()).unwrap_or_default()
        };
        let owner = cx.entity().downgrade();
        let (parameter_toolbar, parameter_table) = self.sign_parameter_ui(cx);
        let source_label = match self.sign_source {
            "URL" => "tools.sign_extract.url_input",
            "JSON" => "tools.sign_extract.json_input",
            "Form-data" => "tools.sign_extract.multipart_input",
            "x-www-form-urlencoded" => "tools.sign_extract.form_input",
            _ => "tools.sign_extract.csv_input",
        };
        use gpui_component::resizable::{h_resizable, resizable_panel};
        let left = div()
            .v_flex()
            .size_full()
            .min_h_0()
            .min_w_0()
            .gap_2()
            .p_3()
            .child(parameter_toolbar)
            .child(
                div()
                    .h(px(128.))
                    .w_full()
                    .flex_shrink_0()
                    .child(Self::render_tool_editor(
                        &self.sign_url,
                        6,
                        source_label,
                        None,
                        cx,
                    )),
            )
            .child(
                div()
                    .h_flex()
                    .justify_between()
                    .child(t(cx, "tools.sign_extract.parameters"))
                    .child(
                        Button::new("extract-sign-parameters")
                            .small()
                            .icon(IconName::ArrowDown)
                            .label(t(cx, "tools.sign_extract.extract"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.extract_sign_parameters(window, cx)
                            })),
                    ),
            )
            .child(div().flex_1().min_h_0().child(parameter_table));
        let right = div()
            .id("signing-rule-pane")
            .v_flex()
            .size_full()
            .min_w_0()
            .gap_2()
            .p_3()
            .child(
                div()
                    .h_flex()
                    .gap_2()
                    .flex_wrap()
                    .child(div().flex_1().child(t(cx, "tools.sign_rule")))
                    .child(
                        Button::new("pick-sign-parameter")
                            .small()
                            .ghost()
                            .icon(IconName::Plus)
                            .label(t(cx, "tools.sign_pick"))
                            .dropdown_menu(move |mut menu, _, cx| {
                                let constant_owner = owner.clone();
                                menu = menu.item(PopupMenuItem::new(t(cx, "tools.sign_constant")).on_click(move |_, window, cx| {
                                    let owner = constant_owner.clone();
                                    window.defer(cx, move |window, cx| {
                                        let input = cx.new(|cx| InputState::new(window, cx));
                                        window.open_dialog(cx, move |dialog, _, cx| {
                                            let input = input.clone();
                                            let owner = owner.clone();
                                            dialog.title(t(cx, "tools.sign_constant"))
                                                .child(Input::new(&input).cleanable(true).w_full())
                                                .footer(move |_, _, _, cx| {
                                                    let input = input.clone(); let owner = owner.clone();
                                                    vec![crate::feedback::actions()
                                                        .child(crate::feedback::close_button(cx))
                                                        .child(Button::new("insert-sign-constant").primary().label(t(cx, "feedback.confirm"))
                                                            .on_click(move |_, window, cx| {
                                                                let value = input.read(cx).value().to_string();
                                                                let literal = serde_json::to_string(&value).unwrap_or_default();
                                                                window.close_dialog(cx);
                                                                let _ = owner.update(cx, |this,cx| this.append_sign_parameter(&literal,window,cx));
                                                            })).into_any_element()]
                                                })
                                        });
                                    });
                                })).separator();
                                for parameter in &parameters {
                                    let owner = owner.clone();
                                    let parameter = parameter.clone();
                                    menu =
                                        menu.item(PopupMenuItem::new(parameter.clone()).on_click(
                                            move |_, window, cx| {
                                                let _ = owner.update(cx, |this, cx| {
                                                    this.append_sign_parameter(
                                                        &parameter, window, cx,
                                                    )
                                                });
                                            },
                                        ));
                                }
                                menu
                            }),
                    )
                    .child(
                        Button::new("append-sign-key-variable")
                            .small()
                            .ghost()
                            .icon(IconName::Plus)
                            .label(crate::locale::tr(
                                cx,
                                "tools.sign_add_key",
                                &[("variable", "{signKey}")],
                            ))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.append_sign_parameter("{signKey}", window, cx)
                            })),
                    ),
            )
            .child(Input::new(&self.sign_rule).cleanable(true).w_full())
            .child(
                div()
                    .h_flex()
                    .gap_2()
                    .flex_wrap()
                    .child(Input::new(&self.sign_key).cleanable(true).w(px(240.))),
            )
            .child(
                div()
                    .h_flex()
                    .gap_2()
                    .child(t(cx, "tools.result"))
                    .child(div().flex_1())
                    .child(
                        Button::new("calculate-signature")
                            .small()
                            .primary()
                            .label(t(cx, "tools.sign_calculate"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.calculate_signature(window, cx)
                            })),
                    )
                    .child(
                        Button::new("copy-signature")
                            .small()
                            .ghost()
                            .icon(IconName::Copy)
                            .label(t(cx, "tools.copy"))
                            .disabled(self.sign_output.read(cx).value().is_empty())
                            .on_click(move |_, _, cx| {
                                copy_tool_text(output.read(cx).value().to_string(), cx)
                            }),
                    ),
            )
            .when_some(self.sign_status.clone(), |body, status| {
                body.child(div().text_sm().text_color(cx.theme().danger).child(status))
            })
            .when_some(self.sign_comparison.as_ref(), |body, comparison| {
                let (label, icon, color) = match comparison {
                    SignComparison::Match => (
                        t(cx, "tools.sign_match"),
                        IconName::CircleCheck,
                        cx.theme().success,
                    ),
                    SignComparison::Mismatch => (
                        t(cx, "tools.sign_mismatch"),
                        IconName::CircleX,
                        cx.theme().danger,
                    ),
                    SignComparison::Missing => (
                        t(cx, "tools.sign_no_comparison"),
                        IconName::Info,
                        cx.theme().muted_foreground,
                    ),
                    SignComparison::Ambiguous => (
                        t(cx, "tools.sign_ambiguous_comparison"),
                        IconName::TriangleAlert,
                        cx.theme().warning,
                    ),
                };
                body.child(
                    div()
                        .h_flex()
                        .gap_2()
                        .text_sm()
                        .child(gpui_component::Icon::new(icon).text_color(color))
                        .child(label),
                )
            })
            .child(
                Input::new(&self.sign_output)
                    .disabled(true)
                    .w_full()
                    .font_family(cx.theme().mono_font_family.clone()),
            );
        let content = div()
            .v_flex()
            .size_full()
            .min_h_0()
            .child(div().px_3().pt_2().child(self.signing_alias(cx)))
            .child(
                div().flex_1().min_h_0().child(
                    h_resizable("sign-main-columns")
                        .child(resizable_panel().child(left))
                        .child(resizable_panel().child(right)),
                ),
            );
        self.signing_workbench(
            content.into_any_element(),
            px((f32::from(window.viewport_size().height) - 180.).max(300.)),
            cx,
        )
    }
}
