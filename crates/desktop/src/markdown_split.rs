use super::*;
#[derive(Clone)]
struct MdSplitDrag {
    owner: WeakEntity<CellView>,
    start: std::rc::Rc<std::cell::Cell<Pixels>>,
    ratio: f32,
    width: f32,
    height: f32,
}
impl Render for MdSplitDrag {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div().w(px(2.)).h(px(self.height)).bg(cx.theme().primary)
    }
}
fn drop_split(drag: &MdSplitDrag, window: &mut Window, cx: &mut App) {
    let ratio = (drag.ratio
        + f32::from(window.mouse_position().x - drag.start.get()) / drag.width.max(1.))
    .clamp(0.2, 0.8);
    let _ = drag.owner.update(cx, |this, cx| {
        this.md_ratio = ratio;
        cx.notify();
    });
}
impl CellView {
    pub(super) fn schedule_md_preview(&mut self, cx: &mut Context<Self>) {
        if !matches!(self.cell.content, CellContent::Markdown { .. }) {
            return;
        }
        let source = self.editor.read(cx).value();
        self.md_preview_task = Some(cx.spawn(async move |owner, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(300))
                .await;
            let _ = owner.update(cx, |this, cx| {
                this.md_preview = Some(source);
                cx.notify();
            });
        }));
    }
    pub(super) fn render_md_split(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let height = self.editor_height_limit.clamp(240., 720.);
        let wide = self.md_width >= 680.;
        let owner = cx.entity().downgrade();
        let source = self
            .md_preview
            .clone()
            .unwrap_or_else(|| self.editor.read(cx).value());
        let rendered =
            turbodbn_services::note_images::render_markdown(&self.note_path, source.as_ref());
        let editor = div()
            .key_context("NoteMarkdown")
            .h_full()
            .min_w_0()
            .when(wide, |el| {
                el.w(px((self.md_width - 8.).max(0.) * self.md_ratio))
                    .flex_shrink_0()
            })
            .when(!wide, |el| el.flex_1())
            .child(
                Input::new(&self.editor)
                    .disabled(self.batch_locked)
                    .appearance(false)
                    .bordered(false)
                    .focus_bordered(false)
                    .line_height(px(22.))
                    .size_full(),
            );
        let markdown = TextView::markdown(
            SharedString::from(format!("md-preview-{}", self.cell.id)),
            rendered,
            window,
            cx,
        )
        .code_block_actions(|block, _, cx| {
            let code = block.code().to_string();
            Button::new("md-copy-code")
                .ghost()
                .icon(IconName::Copy)
                .tooltip(t(cx, "tools.copy_code"))
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    cx.write_to_clipboard(ClipboardItem::new_string(code.clone()));
                    crate::feedback::success(t(cx, "tools.copied"), cx);
                })
        })
        .selectable(true)
        .scrollable(true)
        .scrollbar_visible(false);
        let preview_scroll = markdown.scroll_handle(cx);
        let preview = div()
            .relative()
            .h_full()
            .flex_1()
            .min_w_0()
            .overflow_hidden()
            .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
            .child(div().size_full().p_2().pr(px(16.)).child(markdown))
            .child(
                div()
                    .absolute()
                    .right_0()
                    .top_0()
                    .bottom_0()
                    .w(px(12.))
                    .child(
                        Scrollbar::vertical(&preview_scroll).scrollbar_show(ScrollbarShow::Always),
                    ),
            );
        let split = div()
            .relative()
            .h(px(height))
            .w_full()
            .min_w_0()
            .h_flex()
            .on_drop(drop_split)
            .child(
                canvas(
                    move |bounds, _, cx| {
                        let width = f32::from(bounds.size.width);
                        if owner
                            .read_with(cx, |v, _| (v.md_width - width).abs() > 1.)
                            .unwrap_or(false)
                        {
                            let owner = owner.clone();
                            cx.defer(move |cx| {
                                let _ = owner.update(cx, |v, cx| {
                                    v.md_width = width;
                                    cx.notify();
                                });
                            });
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .size_full(),
            )
            .when(wide || !self.md_preview_only, |el| el.child(editor))
            .when(wide, |el| {
                el.child(
                    div()
                        .id("md-live-divider")
                        .w(px(8.))
                        .h_full()
                        .flex_shrink_0()
                        .cursor_col_resize()
                        .border_x_1()
                        .border_color(cx.theme().border)
                        .tooltip(|window, cx| {
                            gpui_component::tooltip::Tooltip::new(t(cx, "notes.md.split_hint"))
                                .build(window, cx)
                        })
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, event: &MouseDownEvent, _, cx| {
                                if event.click_count == 2 {
                                    this.md_ratio = 0.5;
                                    cx.notify();
                                }
                                cx.stop_propagation();
                            }),
                        )
                        .on_drag(
                            MdSplitDrag {
                                owner: cx.entity().downgrade(),
                                start: std::rc::Rc::new(std::cell::Cell::new(px(0.))),
                                ratio: self.md_ratio,
                                width: self.md_width,
                                height,
                            },
                            |drag, _, window, cx| {
                                cx.stop_propagation();
                                drag.start.set(window.mouse_position().x);
                                cx.new(|_| drag.clone())
                            },
                        ),
                )
            })
            .when(wide || self.md_preview_only, |el| el.child(preview));
        div()
            .v_flex()
            .gap_1()
            .w_full()
            .min_w_0()
            .when(!wide, |el| {
                el.child(
                    div()
                        .h_flex()
                        .gap_2()
                        .child(
                            Button::new("md-source")
                                .ghost()
                                .small()
                                .label(t(cx, "notes.md.source"))
                                .selected(!self.md_preview_only)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.md_preview_only = false;
                                    cx.notify();
                                })),
                        )
                        .child(
                            Button::new("md-preview")
                                .ghost()
                                .small()
                                .label(t(cx, "notes.md.preview"))
                                .selected(self.md_preview_only)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.md_preview_only = true;
                                    cx.notify();
                                })),
                        ),
                )
            })
            .child(split)
            .into_any_element()
    }
}
