use super::*;
use gpui_component::resizable::h_resizable;
use gpui_component::scroll::{Scrollbar, ScrollbarShow};

pub(super) type Parameter = (String, String, String);

pub(crate) struct BulkEditor {
    input: Entity<InputState>,
    output: Entity<InputState>,
    scroll: ScrollHandle,
    selected: Option<Vec<usize>>,
    source: csv::StringRecord,
    preview: Vec<csv::StringRecord>,
    width: usize,
    row_count: usize,
    pub(crate) rows: Result<Vec<Parameter>, BulkError>,
    _subscription: Subscription,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BulkError {
    Line(usize),
    Columns,
}

impl BulkEditor {
    fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.input.read(cx).value();
        self.preview.clear();
        self.width = 0;
        self.row_count = 0;
        self.rows = (|| {
            let records = source_records(&text)?;
            self.row_count = records.len();
            self.width = records
                .iter()
                .map(csv::StringRecord::len)
                .max()
                .unwrap_or(0);
            self.source = records.first().cloned().unwrap_or_default();
            self.preview = records.iter().take(100).cloned().collect();
            let columns = self.columns();
            map_records(&records, &columns)
        })();
        let mut writer = csv::Writer::from_writer(Vec::new());
        if let Ok(rows) = &self.rows {
            for (name, kind, value) in rows {
                let _ = writer.write_record([name, kind, value]);
            }
        }
        let output = String::from_utf8(writer.into_inner().unwrap_or_default()).unwrap_or_default();
        self.output
            .update(cx, |input, cx| input.set_value(output, window, cx));
        cx.notify();
    }

    fn columns(&self) -> Vec<usize> {
        self.selected
            .clone()
            .unwrap_or_else(|| match self.source.len() {
                2 => vec![0, 1],
                3 => vec![0, 1, 2],
                _ => vec![],
            })
    }
}

impl Render for BulkEditor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let columns = self.columns();
        let column_width = px(126.);
        let mut table = div().v_flex().w(column_width * self.width);
        table = table.child(div().h_flex().children((0..self.width).map(|index| {
            let role = columns.iter().position(|&i| i == index);
            let key = match role {
                Some(0) => Some("tools.http.key"),
                Some(1) if columns.len() == 3 => Some("tools.http.type"),
                Some(_) => Some("tools.http.value"),
                None => None,
            };
            let letter = csv_column(index);
            Button::new(("bulk-column", index))
                .small()
                .w(column_width)
                .flex_shrink_0()
                .label(key.map_or_else(
                    || letter.clone(),
                    |key| format!("{letter} · {}", t(cx, key)),
                ))
                .selected(role.is_some())
                .on_click(cx.listener(move |this, _, window, cx| {
                    let mut columns = this.columns();
                    if let Some(position) = columns.iter().position(|&i| i == index) {
                        columns.remove(position);
                    } else if columns.len() < 3 {
                        columns.push(index);
                    } else {
                        return;
                    }
                    this.selected = Some(columns);
                    this.refresh(window, cx);
                }))
        })));
        for row in &self.preview {
            table = table.child(div().h_flex().children((0..self.width).map(|column| {
                let value = row.get(column).unwrap_or_default();
                div()
                    .w(column_width)
                    .flex_shrink_0()
                    .px_2()
                    .py_1()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .truncate()
                    .child(value.to_owned())
            })));
        }
        let left = div()
            .v_flex()
            .size_full()
            .min_w_0()
            .gap_1()
            .child(
                div()
                    .h_flex()
                    .justify_between()
                    .child(t(cx, "tools.http.bulk_input"))
                    .when(!self.input.read(cx).value().is_empty(), |bar| {
                        let input = self.input.clone();
                        bar.child(
                            Button::new("bulk-clear-input")
                                .small()
                                .ghost()
                                .icon(IconName::CircleX)
                                .label(t(cx, "tools.clear"))
                                .on_click(move |_, window, cx| {
                                    input.update(cx, |s, cx| {
                                        let end = s.value().encode_utf16().count();
                                        s.replace_text_in_range(Some(0..end), "", window, cx);
                                    })
                                }),
                        )
                    }),
            )
            .child(
                Input::new(&self.input)
                    .cleanable(false)
                    .h(px(135.))
                    .w_full(),
            )
            .child({
                let output = self.output.clone();
                div()
                    .mt_2()
                    .h_flex()
                    .justify_between()
                    .child(t(cx, "tools.http.bulk_output"))
                    .child(
                        Button::new("bulk-copy-output")
                            .small()
                            .ghost()
                            .icon(IconName::Copy)
                            .label(t(cx, "tools.sign_extract.copy"))
                            .disabled(self.output.read(cx).value().is_empty())
                            .on_click(move |_, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(
                                    output.read(cx).value().to_string(),
                                ));
                                crate::feedback::success(t(cx, "tools.copied"), cx);
                            }),
                    )
            })
            .child(Input::new(&self.output).disabled(true).h(px(120.)));
        let right =
            div()
                .v_flex()
                .size_full()
                .min_w_0()
                .min_h_0()
                .gap_1()
                .pl_2()
                .child(if self.row_count > self.preview.len() {
                    crate::locale::tr(
                        cx,
                        "tools.http.bulk_preview_limited",
                        &[("count", &self.row_count.to_string())],
                    )
                } else {
                    t(cx, "tools.http.bulk_preview")
                })
                .child(
                    div()
                        .relative()
                        .flex_1()
                        .min_h_0()
                        .min_w_0()
                        .overflow_hidden()
                        .child(
                            div()
                                .id("bulk-csv-preview")
                                .size_full()
                                .track_scroll(&self.scroll)
                                .overflow_scroll()
                                .child(table),
                        )
                        .child(div().absolute().inset_0().child(
                            Scrollbar::new(&self.scroll).scrollbar_show(ScrollbarShow::Always),
                        )),
                );
        div()
            .v_flex()
            .gap_2()
            .child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(t(cx, "tools.http.bulk_hint")),
            )
            .child(
                div().w_full().h(px(326.)).child(
                    h_resizable("bulk-csv-layout")
                        .child(
                            resizable_panel()
                                .size(px(390.))
                                .size_range(px(180.)..px(700.))
                                .child(left),
                        )
                        .child(
                            resizable_panel()
                                .size_range(px(180.)..Pixels::MAX)
                                .child(right),
                        ),
                ),
            )
            .child(
                div()
                    .min_h(px(20.))
                    .text_sm()
                    .text_color(cx.theme().danger)
                    .children(self.rows.as_ref().err().map(|error| match error {
                        BulkError::Columns => t(cx, "tools.http.bulk_columns"),
                        BulkError::Line(line) => crate::locale::tr(
                            cx,
                            "tools.http.bulk_row",
                            &[("line", &line.to_string())],
                        ),
                    })),
            )
    }
}

pub(crate) fn create_editor(text: String, window: &mut Window, cx: &mut App) -> Entity<BulkEditor> {
    let editor = cx.new(|cx| {
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .multi_line(true)
                .default_value(text)
        });
        let output = cx.new(|cx| InputState::new(window, cx).multi_line(true));
        let subscription = cx.subscribe_in(
            &input,
            window,
            |this: &mut BulkEditor, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Change) {
                    this.refresh(window, cx);
                }
            },
        );
        BulkEditor {
            input,
            output,
            scroll: ScrollHandle::new(),
            selected: None,
            source: csv::StringRecord::new(),
            preview: Vec::new(),
            width: 0,
            row_count: 0,
            rows: Ok(Vec::new()),
            _subscription: subscription,
        }
    });
    editor.update(cx, |editor, cx| editor.refresh(window, cx));
    editor
}
impl HttpTool {
    pub(super) fn bulk_edit(&mut self, kind: usize, window: &mut Window, cx: &mut Context<Self>) {
        let pairs = match kind {
            0 => &self.params,
            1 => &self.headers,
            3 => &self.cookies,
            _ => &self.form,
        };
        let mut writer = csv::Writer::from_writer(Vec::new());
        for pair in pairs.iter().filter(|pair| {
            pair.enabled && pair.file.is_none() && !pair.key.read(cx).value().is_empty()
        }) {
            let _ = writer.write_record([
                pair.key.read(cx).value().as_ref(),
                pair.data_type.as_str(),
                pair.value.read(cx).value().as_ref(),
            ]);
        }
        let text = String::from_utf8(writer.into_inner().unwrap_or_default()).unwrap_or_default();
        let editor = create_editor(text, window, cx);
        let owner = cx.entity().downgrade();
        window.open_dialog(cx, move |dialog, window, cx| {
            let width = (window.viewport_size().width - px(48.)).min(px(980.));
            let editor = editor.clone();
            let owner = owner.clone();
            dialog
                .title(t(cx, "tools.http.bulk"))
                .w(width)
                .child(editor.clone())
                .footer(move |_, _, _, cx| {
                    let editor = editor.clone();
                    let owner = owner.clone();
                    vec![
                        crate::feedback::footer_actions()
                            .child(crate::feedback::close_button(cx))
                            .child(
                                Button::new("apply-bulk-pairs")
                                    .primary()
                                    .label(t(cx, "feedback.confirm"))
                                    .on_click(move |_, window, cx| {
                                        editor.update(cx, |editor, cx| editor.refresh(window, cx));
                                        let Ok(rows) = editor.read(cx).rows.clone() else {
                                            return;
                                        };
                                        if owner
                                            .update(cx, |this, cx| {
                                                let rows = rows
                                                    .into_iter()
                                                    .map(|(name, data_type, value)| {
                                                        let mut pair = this
                                                            .pair(name, value, kind, window, cx);
                                                        pair.data_type = data_type;
                                                        pair
                                                    })
                                                    .collect::<Vec<_>>();
                                                match kind {
                                                    0 => {
                                                        this.params = rows;
                                                        this.sync_url(window, cx);
                                                    }
                                                    1 => this.headers = rows,
                                                    3 => this.cookies = rows,
                                                    _ => {
                                                        this.form
                                                            .retain(|pair| pair.file.is_some());
                                                        this.form.extend(rows);
                                                    }
                                                }
                                                cx.notify();
                                            })
                                            .is_ok()
                                        {
                                            window.close_dialog(cx);
                                        }
                                    }),
                            )
                            .into_any_element(),
                    ]
                })
        });
    }
}

fn source_records(text: &str) -> Result<Vec<csv::StringRecord>, BulkError> {
    if text.len() > 4 * 1024 * 1024 {
        return Err(BulkError::Line(1));
    }
    let lines = text.lines().filter(|line| !line.trim().is_empty());
    if lines.clone().all(|line| {
        line.split_once('=')
            .is_some_and(|(key, _)| !key.contains([',', '"']))
    }) {
        return parse_pairs(text).map_err(BulkError::Line).map(|rows| {
            rows.into_iter()
                .map(|(name, kind, value)| csv::StringRecord::from(vec![name, kind, value]))
                .collect()
        });
    }
    validate_csv_quotes(text)?;
    csv::ReaderBuilder::new()
        .has_headers(false)
        .flexible(true)
        .from_reader(text.as_bytes())
        .records()
        .enumerate()
        .take(1001)
        .map(|(index, row)| {
            let row = row.map_err(|error| {
                BulkError::Line(error.position().map_or(index + 1, |p| p.line() as usize))
            })?;
            if index >= 1000 || row.len() > 256 {
                return Err(BulkError::Line(
                    row.position().map_or(index + 1, |p| p.line() as usize),
                ));
            }
            Ok(row)
        })
        .collect()
}

// The CSV reader accepts incomplete and misplaced quotes. Check quoting before mapping columns.
fn validate_csv_quotes(text: &str) -> Result<(), BulkError> {
    enum Field {
        Start,
        Plain,
        Quoted,
        Closed,
    }
    use Field::*;
    let mut state = Start;
    let mut line = 1;
    for byte in text.bytes() {
        state = match (state, byte) {
            (Start, b'"') | (Closed, b'"') => Quoted,
            (Quoted, b'"') => Closed,
            (Quoted, _) => Quoted,
            (_, b',' | b'\r' | b'\n') => Start,
            (Start | Plain, byte) if byte != b'"' => Plain,
            _ => return Err(BulkError::Line(line)),
        };
        line += usize::from(byte == b'\n');
    }
    if matches!(state, Quoted) {
        return Err(BulkError::Line(line));
    }
    Ok(())
}

fn map_records(
    records: &[csv::StringRecord],
    columns: &[usize],
) -> Result<Vec<Parameter>, BulkError> {
    if records.is_empty() {
        return Ok(Vec::new());
    }
    if !matches!(columns.len(), 2 | 3) {
        return Err(BulkError::Columns);
    }
    records
        .iter()
        .enumerate()
        .map(|(index, row)| {
            let line = row.position().map_or(index + 1, |p| p.line() as usize);
            let field = |index| row.get(index).ok_or(BulkError::Line(line));
            let name = field(columns[0])?;
            let kind = if columns.len() == 3 {
                field(columns[1])?.trim()
            } else {
                "string"
            };
            let value = field(columns[columns.len() - 1])?;
            if name.trim().is_empty()
                || ![
                    "string", "number", "boolean", "integer", "array", "json", "null", "file",
                ]
                .contains(&kind)
            {
                return Err(BulkError::Line(line));
            }
            Ok((name.into(), kind.into(), value.into()))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn bulk_mapping_uses_selected_positions_and_preserves_multiline_values() {
        let records =
            source_records("true,limit,\"20\",integer\ntrue,tag,\"one, two\nthree\",string\n")
                .unwrap();
        let rows = map_records(&records, &[1, 3, 2]).unwrap();
        assert_eq!(rows[0], ("limit".into(), "integer".into(), "20".into()));
        assert_eq!(rows[1].2, "one, two\nthree");
        assert_eq!(map_records(&records, &[1, 0, 2]), Err(BulkError::Line(1)));
        assert_eq!(
            source_records("name,string,\"open"),
            Err(BulkError::Line(1))
        );
    }
}
