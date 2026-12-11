use super::*;
use Operation::*;
use engine::text::Operation;
use gpui_component::resizable::{h_resizable, resizable_panel};

const CODECS: &[(Operation, &str)] = &[
    (Base64Encode, "tools.base64_encode"),
    (Base64Decode, "tools.base64_decode"),
    (HtmlEncode, "tools.html_encode"),
    (HtmlDecode, "tools.html_decode"),
];
const URL: &[(Operation, &str)] = &[
    (UrlEncode, "tools.text_url_encode"),
    (UrlDecode, "tools.text_url_decode"),
    (FormEncode, "tools.text_form_encode"),
    (FormDecode, "tools.text_form_decode"),
];
const ESCAPES: &[(Operation, &str)] = &[
    (Escape, "tools.text_escape"),
    (Unescape, "tools.text_unescape"),
];
const LINES: &[(Operation, &str)] = &[
    (Join, "tools.text_join"),
    (Split, "tools.text_split"),
    (Sort, "tools.text_sort"),
    (SortDescending, "tools.text_sort_desc"),
    (LastWord, "tools.text_last"),
    (LastWordDescending, "tools.text_last_desc"),
    (Reverse, "tools.text_reverse"),
    (Shuffle, "tools.text_shuffle"),
    (Deduplicate, "tools.text_deduplicate"),
    (RemoveEmpty, "tools.text_remove_empty"),
];
const CASE: &[(Operation, &str)] = &[
    (Sentence, "tools.text_sentence"),
    (Lower, "tools.text_lower"),
    (Upper, "tools.text_upper"),
    (Title, "tools.text_title"),
    (Camel, "tools.text_camel"),
    (Pascal, "tools.text_pascal"),
    (Snake, "tools.text_snake"),
    (Constant, "tools.text_constant"),
    (Kebab, "tools.text_kebab"),
    (Cobol, "tools.text_cobol"),
    (Train, "tools.text_train"),
    (Alternate, "tools.text_alternate"),
    (Inverse, "tools.text_inverse"),
];
const GROUPS: &[(&str, &[(Operation, &str)])] = &[
    ("tools.text_codec_group", CODECS),
    ("tools.text_url_group", URL),
    ("tools.text_escape_group", ESCAPES),
    ("tools.text_line_group", LINES),
    ("tools.text_case_group", CASE),
];

fn operation_label(operation: Operation, cx: &App) -> SharedString {
    GROUPS
        .iter()
        .flat_map(|(_, group)| group.iter())
        .find(|(candidate, _)| *candidate == operation)
        .map_or_else(|| t(cx, "tools.text_processing"), |(_, key)| t(cx, key))
}

fn add_operations(
    mut menu: PopupMenu,
    operations: &'static [(Operation, &'static str)],
    action: impl Fn(Operation, &mut Window, &mut App) + Clone + 'static,
    cx: &App,
) -> PopupMenu {
    for &(operation, label) in operations {
        let action = action.clone();
        menu = menu.item(
            PopupMenuItem::new(t(cx, label)).on_click(move |_, window, cx| {
                action(operation, window, cx);
            }),
        );
    }
    menu
}

fn grouped_menu(
    mut menu: PopupMenu,
    action: impl Fn(Operation, &mut Window, &mut App) + Clone + 'static,
    window: &mut Window,
    cx: &mut App,
) -> PopupMenu {
    for &(label, operations) in GROUPS {
        let action = action.clone();
        let submenu = PopupMenu::build(window, cx, move |menu, _, cx| {
            add_operations(menu, operations, action.clone(), cx)
        });
        menu = menu.item(PopupMenuItem::submenu(t(cx, label), submenu));
    }
    menu
}

fn selected_source(field: &Entity<InputState>, cx: &App) -> SharedString {
    let state = field.read(cx);
    let range = state.selection_byte_range();
    let text = state.value();
    if range.is_empty() {
        text
    } else {
        text.get(range).unwrap_or_default().to_owned().into()
    }
}

pub(super) fn editor_menu(
    menu: PopupMenu,
    field: &Entity<InputState>,
    window: &mut Window,
    cx: &mut App,
) -> PopupMenu {
    let source = selected_source(field, cx);
    if source.is_empty() {
        return menu;
    }
    let submenu = PopupMenu::build(window, cx, move |menu, window, cx| {
        let source = source.clone();
        grouped_menu(
            menu,
            move |operation, _, cx| {
                let source = source.clone();
                cx.spawn(async move |cx| {
                    let result = cx
                        .background_executor()
                        .spawn(async move { operation.apply(&source, ",") })
                        .await;
                    let _ = cx.update(|cx| match result {
                        Ok(value) => super::copy_tool_text(value, cx),
                        Err(error) => {
                            crate::feedback::error(crate::locale::message(cx, &error), cx)
                        }
                    });
                })
                .detach();
            },
            window,
            cx,
        )
    });
    menu.separator().item(PopupMenuItem::submenu(
        t(cx, "tools.text_context_copy"),
        submenu,
    ))
}

pub(super) struct TextTool {
    input: Entity<InputState>,
    separator: Entity<InputState>,
    output: Entity<InputState>,
    operation: Operation,
    selected: Option<SharedString>,
    status: Option<SharedString>,
    busy: bool,
    task: Option<Task<()>>,
    revision: u64,
}

impl TextTool {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).multi_line(true).soft_wrap(true));
        let separator = cx.new(|cx| InputState::new(window, cx).default_value(","));
        let output = cx.new(|cx| InputState::new(window, cx).multi_line(true).soft_wrap(true));
        let wrap = cx.global::<crate::preferences::Preferences>().tool_wrap[1];
        for field in [&input, &output] {
            field.update(cx, |state, cx| state.set_soft_wrap(wrap, window, cx));
        }
        let owner = cx.entity().downgrade();
        let field = input.downgrade();
        input.update(cx, |state, _| {
            state.set_context_menu_extension(move |menu, window, cx| {
                let Some(field) = field.upgrade() else {
                    return menu;
                };
                let source = selected_source(&field, cx);
                if source.is_empty() {
                    return menu;
                }
                let selection = !field.read(cx).selection_byte_range().is_empty();
                let owner = owner.clone();
                let submenu = PopupMenu::build(window, cx, move |menu, window, cx| {
                    let owner = owner.clone();
                    let source = source.clone();
                    grouped_menu(
                        menu,
                        move |operation, window, cx| {
                            let _ = owner.update(cx, |this, cx| {
                                this.selected = selection.then(|| source.clone());
                                this.operation = operation;
                                this.schedule(window, cx);
                            });
                        },
                        window,
                        cx,
                    )
                });
                menu.separator().item(PopupMenuItem::submenu(
                    t(cx, "tools.text_processing"),
                    submenu,
                ))
            });
        });
        cx.subscribe_in(&input, window, |this, _, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::Change) {
                this.selected = None;
                this.schedule(window, cx);
            }
        })
        .detach();
        cx.subscribe_in(
            &separator,
            window,
            |this, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Change) {
                    this.schedule(window, cx);
                }
            },
        )
        .detach();
        Self {
            input,
            output,
            separator,
            operation: UrlEncode,
            selected: None,
            status: None,
            busy: false,
            task: None,
            revision: 0,
        }
    }

    fn schedule(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.revision = self.revision.wrapping_add(1);
        let revision = self.revision;
        let input = self
            .selected
            .clone()
            .unwrap_or_else(|| self.input.read(cx).value());
        let separator = self.separator.read(cx).value();
        let operation = self.operation;
        self.status = None;
        self.busy = !input.is_empty();
        self.task = Some(cx.spawn_in(window, async move |owner, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(160))
                .await;
            let result = cx
                .background_executor()
                .spawn(async move {
                    if input.is_empty() {
                        Ok(String::new())
                    } else {
                        operation.apply(&input, &separator)
                    }
                })
                .await;
            let _ = owner.update_in(cx, |this, window, cx| {
                if this.revision != revision {
                    return;
                }
                this.busy = false;
                let text = match result {
                    Ok(text) => text,
                    Err(error) => {
                        this.status = Some(crate::locale::message(cx, &error));
                        String::new()
                    }
                };
                this.output
                    .update(cx, |output, cx| output.set_value(text, window, cx));
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn choose(&mut self, operation: Operation, window: &mut Window, cx: &mut Context<Self>) {
        self.selected = None;
        self.operation = operation;
        self.schedule(window, cx);
    }
}

impl Render for TextTool {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let owner = cx.entity().downgrade();
        let output = self.output.clone();
        let theme = cx.theme();
        let decode = matches!(
            self.operation,
            UrlDecode | Unescape | Base64Decode | HtmlDecode
        );
        let controls = div()
            .id("text-tool-actions")
            .h_flex()
            .gap_1()
            .overflow_x_scroll()
            .children(
                [
                    (Escape, Unescape, "tools.text_escape_group"),
                    (UrlEncode, UrlDecode, "tools.text_url_group"),
                    (Base64Encode, Base64Decode, "tools.text_base64"),
                    (HtmlEncode, HtmlDecode, "tools.text_html"),
                ]
                .into_iter()
                .enumerate()
                .map(|(i, (encode, dec, label))| {
                    Button::new(("text-codec", i))
                        .small()
                        .ghost()
                        .label(t(cx, label))
                        .selected(self.operation == encode || self.operation == dec)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.choose(if decode { dec } else { encode }, window, cx)
                        }))
                }),
            )
            .child(
                div().h_flex().gap_2().child(t(cx, "tools.wrap")).child(
                    gpui_component::switch::Switch::new("text-wrap")
                        .checked(cx.global::<crate::preferences::Preferences>().tool_wrap[1])
                        .on_click(cx.listener(|this, checked, window, cx| {
                            save_tool_wrap(1, *checked, cx);
                            for field in [&this.input, &this.output] {
                                field.update(cx, |state, cx| {
                                    state.set_soft_wrap(*checked, window, cx)
                                });
                            }
                            cx.notify();
                        })),
                ),
            )
            .child(div().flex_1())
            .children(
                [(false, "tools.encode"), (true, "tools.decode")]
                    .into_iter()
                    .map(|(dec, label)| {
                        Button::new(("text-direction", usize::from(dec)))
                            .small()
                            .ghost()
                            .label(t(cx, label))
                            .selected(decode == dec)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                let op = match this.operation {
                                    Escape | Unescape => {
                                        if dec {
                                            Unescape
                                        } else {
                                            Escape
                                        }
                                    }
                                    Base64Encode | Base64Decode => {
                                        if dec {
                                            Base64Decode
                                        } else {
                                            Base64Encode
                                        }
                                    }
                                    HtmlEncode | HtmlDecode => {
                                        if dec {
                                            HtmlDecode
                                        } else {
                                            HtmlEncode
                                        }
                                    }
                                    _ => {
                                        if dec {
                                            UrlDecode
                                        } else {
                                            UrlEncode
                                        }
                                    }
                                };
                                this.choose(op, window, cx);
                            }))
                    }),
            )
            .child(
                Button::new("text-more")
                    .small()
                    .ghost()
                    .flex_shrink_0()
                    .icon(IconName::Ellipsis)
                    .label(t(cx, "tools.text_more"))
                    .dropdown_menu(move |menu, window, cx| {
                        let owner = owner.clone();
                        grouped_menu(
                            menu,
                            move |operation, window, cx| {
                                let _ =
                                    owner.update(cx, |this, cx| this.choose(operation, window, cx));
                            },
                            window,
                            cx,
                        )
                    }),
            );
        let result = div()
            .v_flex()
            .size_full()
            .min_h_0()
            .min_w_0()
            .px_1()
            .pb_1()
            .child(
                div()
                    .h_flex()
                    .justify_between()
                    .h(px(32.))
                    .gap_1()
                    .flex_shrink_0()
                    .child(
                        div()
                            .truncate()
                            .font_semibold()
                            .child(t(cx, "tools.result")),
                    )
                    .child(
                        Button::new("copy-text-result")
                            .small()
                            .ghost()
                            .icon(IconName::Copy)
                            .label(t(cx, "tools.copy"))
                            .disabled(self.busy || self.output.read(cx).value().is_empty())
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
                        .font_family(theme.mono_font_family.clone()),
                ),
            );
        let text = self.input.read(cx).value();
        let lines = if text.is_empty() {
            0
        } else {
            text.split('\n').count()
        };
        let count = crate::locale::tr(
            cx,
            "tools.text_stats",
            &[
                ("chars", &text.chars().count().to_string()),
                ("lines", &lines.to_string()),
                ("bytes", &text.len().to_string()),
            ],
        );
        let mode = operation_label(self.operation, cx);
        let status = self
            .status
            .clone()
            .or_else(|| self.busy.then(|| t(cx, "tools.calculating")));
        let separator = matches!(self.operation, Join | Split).then(|| {
            div()
                .h_flex()
                .gap_1()
                .mr_1()
                .child(t(cx, "tools.text_separator"))
                .child(
                    Input::new(&self.separator)
                        .small()
                        .cleanable(true)
                        .w(px(76.)),
                )
                .into_any_element()
        });
        div()
            .v_flex()
            .size_full()
            .min_h_0()
            .gap_2()
            .p_2()
            .child(controls)
            .child(
                div().flex_1().min_h_0().child(
                    h_resizable(("text-processing", cx.entity_id()))
                        .child(resizable_panel().child(Tools::render_tool_editor(
                            &self.input,
                            0,
                            "tools.input",
                            separator,
                            cx,
                        )))
                        .child(resizable_panel().child(result)),
                ),
            )
            .child(
                div()
                    .h_flex()
                    .flex_wrap()
                    .justify_between()
                    .gap_2()
                    .px_1()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child(
                        div()
                            .h_flex()
                            .gap_2()
                            .flex_wrap()
                            .child(mode)
                            .when(self.selected.is_some(), |bar| {
                                bar.child(t(cx, "tools.text_selection"))
                            })
                            .when_some(status, |bar, status| {
                                bar.child(
                                    div()
                                        .when(self.status.is_some(), |label| {
                                            label.text_color(theme.danger)
                                        })
                                        .child(status),
                                )
                            }),
                    )
                    .child(count),
            )
    }
}
