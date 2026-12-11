use std::rc::Rc;

use gpui::{
    Action, AnyElement, App, AppContext, Bounds, Context, DismissEvent, Empty, Entity,
    EventEmitter, HighlightStyle, InteractiveElement as _, IntoElement, ParentElement, Pixels,
    Point, Render, RenderOnce, ScrollHandle, SharedString, StatefulInteractiveElement, Styled,
    StyledText, Subscription, TextRun, Window, canvas, deferred, div, prelude::FluentBuilder, px,
    relative, rems,
};
use lsp_types::{CompletionItem, CompletionTextEdit};

const MAX_MENU_WIDTH: Pixels = px(560.);
const MAX_MENU_HEIGHT: Pixels = px(240.);
const POPOVER_GAP: Pixels = px(4.);

use crate::{
    ActiveTheme, IndexPath, Selectable, actions, h_flex,
    input::{
        self, InputState, RopeExt,
        popovers::{editor_popover, render_markdown},
    },
    label::Label,
    list::{List, ListDelegate, ListEvent, ListState},
    scroll::{Scrollbar, ScrollbarShow},
};

struct ContextMenuDelegate {
    query: SharedString,
    provider: Rc<dyn input::CompletionProvider>,
    menu: Entity<CompletionMenu>,
    items: Vec<Rc<CompletionItem>>,
    selected_ix: usize,
    column_width: Option<ColumnWidths>,
}

impl ContextMenuDelegate {
    fn set_items(&mut self, items: Vec<CompletionItem>, window: &Window) {
        let fields = items
            .iter()
            .filter(|item| item.kind == Some(lsp_types::CompletionItemKind::FIELD));
        self.column_width = fields.clone().next().map(|_| {
            let mut widths = ColumnWidths {
                name: px(0.),
                data_type: px(0.),
                comment: px(0.),
            };
            for item in fields {
                let (data_type, comment) = column_detail(item);
                widths.name = widths.name.max(text_width(&item.label, window) + px(4.));
                widths.data_type = widths
                    .data_type
                    .max(text_width(data_type, window) + px(4.))
                    .min(px(180.));
                widths.comment = widths
                    .comment
                    .max(text_width(comment, window))
                    .min(px(200.));
            }
            widths
        });
        self.items = items.into_iter().map(Rc::new).collect();
        self.selected_ix = 0;
    }

    fn selected_item(&self) -> Option<&Rc<CompletionItem>> {
        self.items.get(self.selected_ix)
    }
}

#[derive(IntoElement)]
struct CompletionMenuItem {
    ix: usize,
    item: Rc<CompletionItem>,
    children: Vec<AnyElement>,
    selected: bool,
    highlight_prefix: SharedString,
    icon: Option<AnyElement>,
    column_width: Option<ColumnWidths>,
}

impl CompletionMenuItem {
    fn new(ix: usize, item: Rc<CompletionItem>) -> Self {
        Self {
            ix,
            item,
            children: vec![],
            selected: false,
            highlight_prefix: "".into(),
            icon: None,
            column_width: None,
        }
    }

    fn highlight_prefix(mut self, s: impl Into<SharedString>) -> Self {
        self.highlight_prefix = s.into();
        self
    }
}
impl Selectable for CompletionMenuItem {
    fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    fn is_selected(&self) -> bool {
        self.selected
    }
}

impl ParentElement for CompletionMenuItem {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}
impl RenderOnce for CompletionMenuItem {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let item = self.item;

        let deprecated = item.deprecated.unwrap_or(false);
        let mut matched_len = item
            .filter_text
            .as_ref()
            .map(|s| s.len())
            .unwrap_or(self.highlight_prefix.len())
            .min(item.label.len());
        while !item.label.is_char_boundary(matched_len) {
            matched_len -= 1;
        }

        let highlights = vec![(
            0..matched_len,
            HighlightStyle {
                color: Some(cx.theme().blue),
                ..Default::default()
            },
        )];

        let tip = (item.kind == Some(lsp_types::CompletionItemKind::FIELD)).then(|| {
            match &item.documentation {
                Some(lsp_types::Documentation::String(doc)) => doc.clone(),
                _ => format!(
                    "{}\n{}",
                    item.label,
                    item.detail.as_deref().unwrap_or_default()
                ),
            }
        });
        h_flex()
            .id(self.ix)
            .when_some(tip, |row, tip| {
                row.tooltip(move |window, cx| {
                    crate::tooltip::Tooltip::new(tip.clone()).build(window, cx)
                })
            })
            .gap_2()
            .p_1()
            .text_xs()
            .line_height(relative(1.4))
            .rounded_sm()
            .when(item.deprecated.unwrap_or(false), |this| this.line_through())
            .hover(|this| this.bg(cx.theme().accent.opacity(0.8)))
            .when(self.selected, |this| {
                this.bg(cx.theme().accent)
                    .text_color(cx.theme().accent_foreground)
            })
            .children(self.icon)
            .child(
                div()
                    .flex_shrink_0()
                    .when_some(self.column_width, |this, width| {
                        this.w(width.name).whitespace_nowrap()
                    })
                    .when(item.kind==Some(lsp_types::CompletionItemKind::CLASS),|this|this.w(px(190.)).overflow_hidden().text_ellipsis())
                    .when(self.column_width.is_none() && item.kind!=Some(lsp_types::CompletionItemKind::CLASS), |this| {
                        this.max_w(px(280.)).overflow_hidden().text_ellipsis()
                    })
                    .child(StyledText::new(item.label.clone()).with_highlights(highlights)),
            )
            .when_some(self.column_width, |this, widths| {
                let (data_type, comment) = column_detail(&item);
                this.child(
                    div()
                        .w(widths.data_type)
                        .flex_shrink_0()
                        .overflow_hidden()
                        .text_ellipsis()
                        .text_color(cx.theme().muted_foreground)
                        .child(data_type.to_owned()),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .text_ellipsis()
                        .text_color(cx.theme().muted_foreground)
                        .child(comment.to_owned()),
                )
            })
            .when(
                self.column_width.is_none() && item.detail.is_some(),
                |this| {
                    this.child(
                        div().min_w_0().when(item.kind==Some(lsp_types::CompletionItemKind::CLASS),|d|d.w(px(150.)).flex_shrink_0()).overflow_hidden().text_ellipsis().child(
                            Label::new(item.detail.as_deref().unwrap_or("").to_string())
                                .text_color(cx.theme().muted_foreground)
                                .when(deprecated, |this| this.line_through()),
                        ),
                    )
                },
            )
            .children(self.children)
    }
}

impl EventEmitter<DismissEvent> for ContextMenuDelegate {}

impl ListDelegate for ContextMenuDelegate {
    type Item = CompletionMenuItem;

    fn items_count(&self, _: usize, _: &gpui::App) -> usize {
        self.items.len()
    }

    fn render_item(
        &mut self,
        ix: crate::IndexPath,
        _: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> Option<Self::Item> {
        let item = self.items.get(ix.row)?;
        let mut row =
            CompletionMenuItem::new(ix.row, item.clone()).highlight_prefix(self.query.clone());
        row.column_width = (item.kind == Some(lsp_types::CompletionItemKind::FIELD))
            .then_some(self.column_width)
            .flatten();
        row.icon = self.provider.completion_leading(item, cx);
        if self.selected_ix==ix.row {if let Some(trailing)=self.provider.completion_trailing(item,cx){row.children.push(div().flex_1().into_any_element());row.children.push(trailing);}}
        Some(row)
    }

    fn set_selected_index(
        &mut self,
        ix: Option<crate::IndexPath>,
        _: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) {
        self.selected_ix = ix.map(|i| i.row).unwrap_or(0);
        cx.notify();
    }

    fn confirm(&mut self, _: bool, window: &mut Window, cx: &mut Context<ListState<Self>>) {
        let Some(item) = self.selected_item() else {
            return;
        };

        self.menu.update(cx, |this, cx| {
            this.select_item(&item, false, window, cx);
        });
    }
}

/// A context menu for code completions and code actions.
pub struct CompletionMenu {
    offset: usize,
    editor: Entity<InputState>,
    pub(crate) provider: Rc<dyn input::CompletionProvider>,
    list: Entity<ListState<ContextMenuDelegate>>,
    open: bool,
    bounds: Bounds<Pixels>,
    horizontal_scroll: ScrollHandle,

    /// The offset of the first character that triggered the completion.
    pub(crate) trigger_start_offset: Option<usize>,
    query: SharedString,
    _subscriptions: Vec<Subscription>,
}

impl CompletionMenu {
    /// Creates a new `CompletionMenu` with the given offset and completion items.
    ///
    /// NOTE: This element should not call from InputState::new, unless that will stack overflow.
    pub(crate) fn new(
        editor: Entity<InputState>,
        provider: Rc<dyn input::CompletionProvider>,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<Self> {
        cx.new(|cx| {
            let view = cx.entity();
            let menu = ContextMenuDelegate {
                provider: provider.clone(),
                query: SharedString::default(),
                menu: view,
                items: vec![],
                selected_ix: 0,
                column_width: None,
            };

            let list = cx.new(|cx| ListState::new(menu, window, cx));

            let _subscriptions =
                vec![cx.subscribe(&list, |_: &mut Self, _, _: &ListEvent, cx| cx.notify())];

            Self {
                offset: 0,
                editor,
                provider,
                list,
                open: false,
                trigger_start_offset: None,
                query: SharedString::default(),
                bounds: Bounds::default(),
                horizontal_scroll: ScrollHandle::new(),
                _subscriptions,
            }
        })
    }

    fn select_item(
        &mut self,
        item: &CompletionItem,
        tab: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let offset = self.offset;
        let item = item.clone();
        let mut range = self.trigger_start_offset.unwrap_or(self.offset)..self.offset;

        let editor = self.editor.clone();
        let loading = self.provider.completion_loading_label(&item, cx);
        if let Some(label) = &loading {
            let list = self.list.clone();
            let data = item.data.clone();
            let label = label.clone();
            window.defer(cx, move |_, cx| {
                list.update(cx, |list, cx| {
                    let mut items = list.delegate().items.clone();
                    for entry in &mut items {
                        if entry.data == data {
                            let mut pending = (**entry).clone();
                            pending.label = label.clone();
                            pending.detail = None;
                            *entry = Rc::new(pending);
                        }
                    }
                    list.delegate_mut().items = items;
                    cx.notify();
                })
            });
        }

        cx.spawn_in(window, async move |_, cx| {
            editor.update_in(cx, |editor, window, cx| {
                editor.focus(window, cx);
                if let Some(provider) = editor.lsp.completion_provider.clone() {
                    if provider.completion_selected_with_kind(&item, tab, window, cx) {
                        return;
                    }
                }
                editor.completion_inserting = true;

                let mut new_text = item.label.clone();
                if let Some(text_edit) = item.text_edit.as_ref() {
                    match text_edit {
                        CompletionTextEdit::Edit(edit) => {
                            new_text = edit.new_text.clone();
                            range.start = editor.text.position_to_offset(&edit.range.start);
                            range.end = editor.text.position_to_offset(&edit.range.end);
                        }
                        CompletionTextEdit::InsertAndReplace(edit) => {
                            new_text = edit.new_text.clone();
                            range.start = editor.text.position_to_offset(&edit.replace.start);
                            range.end = editor.text.position_to_offset(&edit.replace.end);
                        }
                    }
                } else if let Some(insert_text) = item.insert_text.clone() {
                    new_text = insert_text;
                    range = offset..offset;
                }

                editor.replace_text_in_range_silent(
                    Some(editor.range_to_utf16(&range)),
                    &new_text,
                    window,
                    cx,
                );
                editor.completion_inserting = false;
                // FIXME: Input not get the focus
                editor.focus(window, cx);
            })
        })
        .detach();

        if loading.is_none() {
            self.hide(cx);
        } else {
            cx.notify();
        }
    }

    pub(crate) fn handle_action(
        &mut self,
        action: Box<dyn Action>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.open {
            return false;
        }

        cx.propagate();
        if action.partial_eq(&input::Enter { secondary: false }) {
            self.on_action_enter(window, cx);
        } else if action.partial_eq(&input::IndentInline) {
            if let Some(item) = self.list.read(cx).delegate().selected_item().cloned() {
                self.select_item(&item, true, window, cx);
            }
        } else if action.partial_eq(&input::Escape) {
            self.on_action_escape(window, cx);
        } else if action.partial_eq(&input::MoveUp) {
            self.on_action_up(window, cx);
        } else if action.partial_eq(&input::MoveDown) {
            self.on_action_down(window, cx);
        } else {
            return false;
        }

        true
    }

    fn on_action_enter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(item) = self.list.read(cx).delegate().selected_item().cloned() else {
            return;
        };
        self.select_item(&item, false, window, cx);
    }

    fn on_action_escape(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.hide(cx);
    }

    fn on_action_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.list.update(cx, |this, cx| {
            this.on_action_select_prev(&actions::SelectUp, window, cx)
        });
    }

    fn on_action_down(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.list.update(cx, |this, cx| {
            this.on_action_select_next(&actions::SelectDown, window, cx)
        });
    }

    pub(crate) fn is_open(&self) -> bool {
        self.open
    }

    /// Hide the completion menu and reset the trigger start offset.
    pub(crate) fn hide(&mut self, cx: &mut Context<Self>) {
        self.open = false;
        self.trigger_start_offset = None;
        cx.notify();
    }

    /// Sets the trigger start offset if it is not already set.
    pub(crate) fn update_query(&mut self, start_offset: usize, query: impl Into<SharedString>) {
        if self.trigger_start_offset.is_none() {
            self.trigger_start_offset = Some(start_offset);
        }
        self.query = query.into();
    }

    pub(crate) fn show(
        &mut self,
        offset: usize,
        items: impl Into<Vec<CompletionItem>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let items = items.into();
        self.offset = offset;
        self.open = true;
        self.list.update(cx, |this, cx| {
            this.delegate_mut().provider = self.provider.clone();
            let longest_ix = items
                .iter()
                .enumerate()
                .max_by_key(|(_, item)| {
                    item.label.len() + item.detail.as_ref().map(|d| d.len()).unwrap_or(0)
                })
                .map(|(ix, _)| ix)
                .unwrap_or(0);

            this.delegate_mut().query = self.query.clone();
            this.delegate_mut().set_items(items, window);
            this.set_selected_index(Some(IndexPath::new(0)), window, cx);
            this.set_item_to_measure_index(IndexPath::new(longest_ix), window, cx);
        });

        cx.notify();
    }

    fn origin(&self, cx: &App) -> Option<Point<Pixels>> {
        let editor = self.editor.read(cx);
        let Some(last_layout) = editor.last_layout.as_ref() else {
            return None;
        };
        let Some(cursor_origin) = last_layout.cursor_bounds.map(|b| b.origin) else {
            return None;
        };

        let scroll_origin = self.editor.read(cx).scroll_handle.offset();

        Some(
            scroll_origin + cursor_origin - editor.input_bounds.origin
                + Point::new(-px(4.), last_layout.line_height + px(4.)),
        )
    }
}

impl Render for CompletionMenu {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.open {
            return Empty.into_any_element();
        }

        if self.list.read(cx).delegate().items.is_empty() {
            self.open = false;
            return Empty.into_any_element();
        }

        let view = cx.entity();

        let Some(mut pos) = self.origin(cx) else {
            return Empty.into_any_element();
        };

        let footer = self.provider.completion_footer(window, cx);
        let selected_item = self.list.read(cx).delegate().selected_item().cloned();
        let doc_id = selected_item
            .as_ref()
            .map(|item| SharedString::from(format!("completion-documentation-{}", item.label)))
            .unwrap_or_else(|| "completion-documentation".into());
        let custom_documentation = selected_item
            .as_ref()
            .and_then(|item| self.provider.completion_documentation(item, window, cx));
        let selected_documentation = self
            .list
            .read(cx)
            .delegate()
            .selected_item()
            .and_then(|item| item.documentation.clone());

        let editor_bounds = self.editor.read(cx).input_bounds;
        let column_width = self.list.read(cx).delegate().column_width;
        let edge = if column_width.is_some() {
            window.bounds().size.width
        } else {
            editor_bounds.right().min(window.bounds().size.width)
        } - px(8.);
        let mut abs_pos = editor_bounds.origin + pos;
        let preferred_width = if column_width.is_some() {
            px(420.)
        } else {
            px(200.)
        };
        let left_edge = if column_width.is_some() {
            px(8.)
        } else {
            editor_bounds.left()
        };
        if edge - abs_pos.x < preferred_width {
            let shift =
                (preferred_width - (edge - abs_pos.x)).min((abs_pos.x - left_edge).max(px(0.)));
            pos.x -= shift;
            abs_pos.x -= shift;
        }
        let max_width = MAX_MENU_WIDTH.min((edge - abs_pos.x).max(px(120.)));
        let content_width = self
            .list
            .read(cx)
            .delegate()
            .items
            .iter()
            .map(|item| {
                item.label.chars().count() + item.detail.as_deref().unwrap_or("").chars().count()
            })
            .max()
            .unwrap_or(0)
            .min(72);
        let has_tables=self.list.read(cx).delegate().items.iter().any(|item|item.kind==Some(lsp_types::CompletionItemKind::CLASS));
        let menu_width = column_width
            .map(|widths| (widths.content_width() + px(10.)).max(px(420.)))
            .unwrap_or_else(|| {
                px((content_width as f32 * 7.5 + 32.).max(if footer.is_some() || has_tables {
                    520.
                } else {
                    200.
                }))
            })
            .min(max_width);
        // Popover padding and borders belong to the viewport, not the scrollable content.
        let viewport_width = (menu_width - px(10.)).max(px(0.));
        let list_width = column_width
            .map(|widths| widths.content_width().max(viewport_width))
            .unwrap_or(viewport_width);
        let horizontal_overflow = column_width.is_some() && list_width > viewport_width + px(0.5);
        let horizontal_gutter = if horizontal_overflow { px(14.) } else { px(0.) };
        let vertical_scroll = self.list.read(cx).scroll_handle().clone();
        let doc_width = px(360.).min(max_width);
        let vertical_layout = abs_pos.x + menu_width + doc_width + POPOVER_GAP > edge;
        let documentation = custom_documentation.or_else(|| {
            selected_documentation.map(|documentation| {
                let doc = match documentation {
                    lsp_types::Documentation::String(s) => s,
                    lsp_types::Documentation::MarkupContent(mc) => mc.value,
                };
                render_markdown("completion-doc-text", doc, window, cx).into_any_element()
            })
        });
        let mut doc_height = px(260.);
        let rows = self.list.read(cx).delegate().items.len().min(10);
        let list_height = (px(rows as f32 * 24. + 12.)
            + if footer.is_some() { px(32.) } else { px(0.) })
        .min(MAX_MENU_HEIGHT);
        let required = if documentation.is_some() {
            if vertical_layout {
                list_height + doc_height + POPOVER_GAP
            } else {
                list_height.max(doc_height)
            }
        } else {
            list_height
        };
        let below = (window.bounds().size.height - abs_pos.y - px(12.)).max(px(0.));
        if required > below && abs_pos.y > required + px(36.) {
            pos.y -= required + px(30.);
        } else if documentation.is_some() && vertical_layout {
            doc_height = doc_height.min((below - list_height - POPOVER_GAP).max(px(100.)));
        }

        deferred(
            div()
                .absolute()
                .left(pos.x)
                .top(pos.y)
                .flex()
                .flex_row()
                .gap(POPOVER_GAP)
                .items_start()
                .when(vertical_layout, |this| this.flex_col())
                .child(
                    editor_popover("completion-menu", cx)
                        .w(menu_width)
                        .max_w(max_width)
                        .min_w(px(120.))
                        .child(if column_width.is_some() {
                            div()
                                .relative()
                                .w_full()
                                .min_w_0()
                                .overflow_hidden()
                                .pb(horizontal_gutter)
                                .child(
                                    div()
                                        .id("completion-horizontal-scroll")
                                        .w_full()
                                        .overflow_x_scroll()
                                        .track_scroll(&self.horizontal_scroll)
                                        .child(
                                            div().w(list_width).flex_shrink_0().pr(px(14.)).child(
                                                List::new(&self.list)
                                                    .max_h(MAX_MENU_HEIGHT - horizontal_gutter)
                                                    .scrollbar_visible(false),
                                            ),
                                        ),
                                )
                                .child(
                                    div()
                                        .absolute()
                                        .right_0()
                                        .top_0()
                                        .bottom(horizontal_gutter)
                                        .w(px(12.))
                                        .child(
                                            Scrollbar::vertical(&vertical_scroll)
                                                .scrollbar_show(ScrollbarShow::Always),
                                        ),
                                )
                                .when(horizontal_overflow, |this| {
                                    this.child(
                                        div()
                                            .absolute()
                                            .bottom_0()
                                            .left_0()
                                            .right(px(14.))
                                            .h(px(12.))
                                            .child(
                                                Scrollbar::horizontal(&self.horizontal_scroll)
                                                    .scrollbar_show(ScrollbarShow::Always),
                                            ),
                                    )
                                })
                                .into_any_element()
                        } else {
                            List::new(&self.list)
                                .max_h(MAX_MENU_HEIGHT)
                                .into_any_element()
                        })
                        .children(footer)
                        .child(
                            canvas(
                                move |bounds, _, cx| view.update(cx, |r, _| r.bounds = bounds),
                                |_, _, _, _| {},
                            )
                            .absolute()
                            .size_full(),
                        ),
                )
                .when_some(documentation, |this, doc| {
                    this.child(
                        editor_popover(doc_id, cx)
                            .w(doc_width)
                            .max_w(max_width)
                            .max_h(doc_height)
                            .overflow_y_scroll()
                            .px_2()
                            .child(doc),
                    )
                })
                .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                    this.provider.completion_cancelled();
                    this.hide(cx);
                })),
        )
        .into_any_element()
    }
}

#[derive(Clone, Copy)]
struct ColumnWidths {
    name: Pixels,
    data_type: Pixels,
    comment: Pixels,
}

impl ColumnWidths {
    fn content_width(self) -> Pixels {
        // Type icon, row padding, column gaps, and a separate vertical scrollbar gutter.
        self.name + self.data_type + self.comment + px(64.)
    }
}

fn column_detail(item: &CompletionItem) -> (&str, &str) {
    if let Some(data) = &item.data
        && let Some(data_type) = data.get("column_type").and_then(|value| value.as_str())
    {
        return (
            data_type,
            data.get("column_comment")
                .and_then(|value| value.as_str())
                .unwrap_or_default(),
        );
    }
    let detail = item.detail.as_deref().unwrap_or_default();
    detail.split_once(" · ").unwrap_or((detail, ""))
}

fn text_width(text: &str, window: &Window) -> Pixels {
    if text.is_empty() {
        return px(0.);
    }
    let style = window.text_style();
    let run = TextRun {
        len: text.len(),
        font: style.font(),
        color: style.color,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    window
        .text_system()
        .shape_line(
            text.to_owned().into(),
            rems(0.75).to_pixels(window.rem_size()),
            &[run],
            None,
        )
        .width
}
