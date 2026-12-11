use super::copy_tool_text;
use crate::locale::t;
use gpui::{prelude::*, *};
use gpui_component::{
    ActiveTheme, IconName, Sizable, StyledExt,
    button::{Button, ButtonVariants},
    menu::PopupMenuItem,
};
use std::{collections::HashSet, ops::Range};
#[derive(Default)]
pub(super) struct JsonPreview {
    lines: Vec<JsonLine>,
    highlights: Vec<(Range<usize>, HighlightStyle)>,
}

struct JsonLine {
    text: String,
    offset: usize,
    end: Option<usize>,
}

impl JsonPreview {
    pub(super) fn new(text: &str, theme: &gpui_component::highlighter::HighlightTheme) -> Self {
        use gpui_component::{Rope, highlighter::SyntaxHighlighter};

        let mut syntax = SyntaxHighlighter::new("json");
        syntax.update(None, &Rope::from_str(text));
        let highlights = syntax.styles(&(0..text.len()), theme);
        let mut lines: Vec<JsonLine> = Vec::new();
        let mut openings = Vec::new();
        let mut offset = 0;
        for line in text.lines() {
            // The pretty serializer puts each nonempty container's delimiters
            // on separate lines. Quoted values always end with a quote or comma.
            let trimmed = line.trim();
            let index = lines.len();
            if trimmed.starts_with(['}', ']'])
                && let Some(opening) = openings.pop()
            {
                let opening: &mut JsonLine = &mut lines[opening];
                opening.end = Some(index);
            }
            if trimmed.ends_with(['{', '[']) {
                openings.push(index);
            }
            lines.push(JsonLine {
                text: line.to_owned(),
                offset,
                end: None,
            });
            offset += line.len() + 1;
        }
        Self { lines, highlights }
    }
}

pub(crate) struct JsonTree {
    focus: FocusHandle,
    json_output: String,
    json_preview: JsonPreview,
    json_list: ListState,
    json_rows: Vec<usize>,
    json_folded: HashSet<usize>,
    json_selection: Option<((usize, usize), (usize, usize))>,
}

impl JsonTree {
    pub(crate) fn new(cx: &mut Context<Self>) -> Self {
        Self {
            focus: cx.focus_handle(),
            json_output: String::new(),
            json_preview: JsonPreview::default(),
            json_list: ListState::new(0, ListAlignment::Top, px(200.)),
            json_rows: Vec::new(),
            json_folded: HashSet::new(),
            json_selection: None,
        }
    }

    pub(crate) fn text(&self) -> &str {
        &self.json_output
    }

    pub(crate) fn set_pretty(&mut self, text: String, cx: &mut Context<Self>) {
        if self.json_output != text {
            let preview = JsonPreview::new(&text, &cx.theme().highlight_theme);
            self.set_json_result(text, preview);
            cx.notify();
        }
    }

    pub(super) fn set_json_result(&mut self, text: String, preview: JsonPreview) {
        if self.json_output != text {
            self.json_folded.clear();
            self.json_selection = None;
            self.json_rows = (0..preview.lines.len()).collect();
            self.json_list.reset(self.json_rows.len());
        }
        self.json_output = text;
        self.json_preview = preview;
    }

    fn toggle_json_node(&mut self, index: usize, cx: &mut Context<Self>) {
        let Ok(row) = self.json_rows.binary_search(&index) else {
            return;
        };
        let Some(end) = self.json_preview.lines[index].end else {
            return;
        };
        self.json_selection = None;
        let start = row + 1;
        if self.json_folded.remove(&index) {
            let mut children = Vec::new();
            let mut line = index + 1;
            while line <= end {
                children.push(line);
                line = match self.json_preview.lines[line].end {
                    Some(end) if self.json_folded.contains(&line) => end + 1,
                    _ => line + 1,
                };
            }
            self.json_list.splice(row..start, children.len() + 1);
            self.json_rows.splice(start..start, children);
        } else {
            self.json_folded.insert(index);
            let stop = self.json_rows.partition_point(|&line| line <= end);
            self.json_list.splice(row..stop, 1);
            self.json_rows.drain(start..stop);
        }
        cx.notify();
    }

    fn json_node(&self, index: usize) -> Option<(Option<String>, String)> {
        let line = self.json_preview.lines.get(index)?;
        let text = line.text.trim_start();
        if text.starts_with(['}', ']']) {
            return None;
        }
        let mut key = None;
        let mut value = text;
        if text.starts_with('"') {
            let mut tokens = serde_json::Deserializer::from_str(text).into_iter::<String>();
            if tokens.next()?.is_err() {
                return None;
            }
            let end = tokens.byte_offset();
            if let Some(tail) = text[end..].trim_start().strip_prefix(':') {
                key = Some(text[..end].to_owned());
                value = tail.trim_start();
            }
        }
        let indent = line.text.len() - text.len();
        let mut value = value.trim_end_matches(',').to_owned();
        if let Some(end) = line.end {
            for child in &self.json_preview.lines[index + 1..=end] {
                value.push('\n');
                value.push_str(child.text.get(indent..).unwrap_or(&child.text));
            }
            if value.ends_with(',') {
                value.pop();
            }
        }
        Some((key, value))
    }

    fn json_line_text(&self, index: usize) -> String {
        let line = &self.json_preview.lines[index];
        let tabs = line.text.bytes().take_while(|&byte| byte == b'\t').count();
        let mut text = format!("{}{}", "    ".repeat(tabs), &line.text[tabs..]);
        if let Some(end) = line.end.filter(|_| self.json_folded.contains(&index)) {
            text.push_str(" … ");
            text.push_str(self.json_preview.lines[end].text.trim_start());
        }
        text
    }

    fn json_selection_on_line(&self, index: usize, len: usize) -> Range<usize> {
        let Some((a, b)) = self.json_selection else {
            return 0..0;
        };
        let (start, end) = (a.min(b), a.max(b));
        if index < start.0 || index > end.0 {
            return 0..0;
        }
        let from = if index == start.0 {
            start.1.min(len)
        } else {
            0
        };
        let to = if index == end.0 { end.1.min(len) } else { len };
        from..to
    }

    fn json_selected_text(&self) -> Option<String> {
        let (a, b) = self.json_selection?;
        if a == b {
            return None;
        }
        let (start, end) = (a.min(b), a.max(b));
        let from = self.json_rows.partition_point(|index| *index < start.0);
        let to = self.json_rows.partition_point(|index| *index <= end.0);
        Some(
            self.json_rows[from..to]
                .iter()
                .map(|&index| {
                    let text = self.json_line_text(index);
                    text[self.json_selection_on_line(index, text.len())].to_owned()
                })
                .collect::<Vec<_>>()
                .join("\n"),
        )
    }

    fn render_json_line(&self, row: usize, cx: &Context<Self>) -> impl IntoElement {
        let index = self.json_rows[row];
        let line = &self.json_preview.lines[index];
        let folded = self.json_folded.contains(&index);
        let end_offset = line.offset + line.text.len();
        let first_style = self
            .json_preview
            .highlights
            .partition_point(|(range, _)| range.end <= line.offset);
        let styles = self.json_preview.highlights[first_style..]
            .iter()
            .take_while(|(range, _)| range.start < end_offset)
            .map(|(range, style)| {
                (
                    range.start.saturating_sub(line.offset)
                        ..range.end.min(end_offset) - line.offset,
                    *style,
                )
            });
        let tabs = line.text.bytes().take_while(|&byte| byte == b'\t').count();
        let content = self.json_line_text(index);
        let len = content.len();
        // Tab expansion changes byte offsets for the syntax highlight ranges.
        let added_indent = tabs * 3;
        let indent_bytes = line.text.len() - line.text.trim_start().len();
        let styles = styles.filter_map(|(range, style)| {
            (range.end > indent_bytes).then(|| {
                (
                    range.start.max(indent_bytes) + added_indent..range.end + added_indent,
                    style,
                )
            })
        });
        let selection = self.json_selection_on_line(index, len);
        let content: SharedString = content.into();
        let click_text = content.clone();
        let text = StyledText::new(content).with_highlights(combine_highlights(
            styles,
            [(
                selection,
                HighlightStyle {
                    background_color: Some(cx.theme().selection),
                    ..Default::default()
                },
            )],
        ));
        let layout = text.layout().clone();
        let drag_layout = layout.clone();
        let owner = cx.entity().downgrade();
        let row =
            div()
                .h_flex()
                .items_start()
                .min_h(px(22.))
                .font_family(cx.theme().mono_font_family.clone())
                .child(
                    div()
                        .w(px(48.))
                        .flex_shrink_0()
                        .pr_1()
                        .text_right()
                        .text_color(cx.theme().muted_foreground)
                        .child((index + 1).to_string()),
                )
                .child(div().w(px(22.)).h(px(22.)).flex_shrink_0().when(
                    line.end.is_some(),
                    |gutter| {
                        gutter.child(
                            Button::new(("json-fold", index))
                                .xsmall()
                                .ghost()
                                .icon(if folded {
                                    IconName::ChevronRight
                                } else {
                                    IconName::ChevronDown
                                })
                                .tooltip(t(
                                    cx,
                                    if folded {
                                        "tools.json_expand_node"
                                    } else {
                                        "tools.json_collapse_node"
                                    },
                                ))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.toggle_json_node(index, cx)
                                })),
                        )
                    },
                ))
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .pr_2()
                        .when(
                            cx.global::<crate::preferences::Preferences>().tool_wrap[2],
                            |d| d.whitespace_normal(),
                        )
                        .when(
                            !cx.global::<crate::preferences::Preferences>().tool_wrap[2],
                            |d| d.whitespace_nowrap(),
                        )
                        .id(("json-select-row", index))
                        .cursor(CursorStyle::IBeam)
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                                let byte = layout
                                    .index_for_position(event.position)
                                    .unwrap_or_else(|byte| byte)
                                    .min(len);
                                let point = (index, byte);
                                this.focus.focus(window);
                                this.json_selection = Some(if event.click_count == 2 {
                                    let span = json_double_click_range(&click_text, byte);
                                    ((index, span.start), (index, span.end))
                                } else {
                                    (point, point)
                                });
                                cx.notify();
                            }),
                        )
                        .on_mouse_move(cx.listener(move |this, event: &MouseMoveEvent, _, cx| {
                            if event.pressed_button != Some(MouseButton::Left) {
                                return;
                            }
                            if let Some((anchor, previous)) = this.json_selection {
                                let byte = drag_layout
                                    .index_for_position(event.position)
                                    .unwrap_or_else(|byte| byte)
                                    .min(len);
                                let point = (index, byte);
                                if point != previous {
                                    this.json_selection = Some((anchor, point));
                                    cx.notify();
                                }
                            }
                        }))
                        .child(text),
                );
        crate::context_menu::scoped(("json-row", index), row, move |mut menu, _, cx| {
            let Some(owner) = owner.upgrade() else {
                return menu;
            };
            let tools = owner.read(cx);
            if let Some(selected) = tools.json_selected_text() {
                menu = menu.item(
                    PopupMenuItem::new(t(cx, "tools.json_copy_selection"))
                        .on_click(move |_, _, cx| copy_tool_text(selected.clone(), cx)),
                );
            }
            if let Some((key, value)) = tools.json_node(index) {
                let is_container = value.starts_with(['{', '[']);
                if let Some(key) = key {
                    let node = format!("{{\n  {key}: {}\n}}", value.replace('\n', "\n  "));
                    menu = menu.item(
                        PopupMenuItem::new(t(cx, "tools.json_copy_member"))
                            .on_click(move |_, _, cx| copy_tool_text(node.clone(), cx)),
                    );
                } else if is_container {
                    let node = value.clone();
                    menu = menu.item(
                        PopupMenuItem::new(t(cx, "tools.json_copy_member"))
                            .on_click(move |_, _, cx| copy_tool_text(node.clone(), cx)),
                    );
                }
                let value = serde_json::from_str::<String>(&value).unwrap_or(value);
                menu = menu.item(
                    PopupMenuItem::new(t(cx, "tools.json_copy_value"))
                        .on_click(move |_, _, cx| copy_tool_text(value.clone(), cx)),
                );
            }
            menu
        })
    }
}
impl Render for JsonTree {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .id("json-result-preview")
            .track_focus(&self.focus)
            .key_context("Input")
            .on_action(cx.listener(|this, _: &gpui_component::input::Copy, _, cx| {
                if let Some(text) = this.json_selected_text() {
                    copy_tool_text(text, cx);
                } else {
                    cx.propagate();
                }
            }))
            .overflow_hidden()
            .border_1()
            .border_color(cx.theme().border)
            .rounded_md()
            .bg(cx.theme().background)
            .child(
                gpui::list(
                    self.json_list.clone(),
                    cx.processor(|this, row, _, cx| {
                        this.render_json_line(row, cx).into_any_element()
                    }),
                )
                .size_full(),
            )
    }
}
fn json_double_click_range(text: &str, byte: usize) -> Range<usize> {
    use gpui_component::{Rope, RopeExt as _};

    let mut quote = None;
    let mut escaped = false;
    for (offset, ch) in text.char_indices() {
        if let Some(open) = quote {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                if (open..=offset).contains(&byte) {
                    return open + 1..offset;
                }
                quote = None;
            }
        } else if ch == '"' {
            quote = Some(offset);
        }
    }

    Rope::from_str(text).word_range(byte).unwrap_or(byte..byte)
}
