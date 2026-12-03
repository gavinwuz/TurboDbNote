use crate::locale::t;
use gpui::{prelude::*, *};
use gpui_component::{
    ActiveTheme, Icon, IconName, StyledExt,
    button::{Button, ButtonVariants},
    menu::{ContextMenuExt, PopupMenu, PopupMenuItem},
};

#[derive(Clone, Copy, Debug)]
pub enum CloseMode {
    Current,
    Others,
    Right,
    Left,
    All,
    Notes,
    Data,
    Structure,
}
#[derive(Clone)]
pub struct CloseTabs {
    pub name: String,
    pub mode: CloseMode,
}
pub struct NewNote(pub String);
#[derive(Clone)]
pub enum LayoutAction {
    Detach(String),
    Activate(String),
    Select(String),
    Restore(String),
    MoveTo {
        name: String,
        pane: usize,
    },
    ClosePane(usize),
    Move {
        from: String,
        to: String,
    },
    Reorder {
        name: String,
        position: MovePosition,
    },
    Split {
        name: String,
        left: bool,
    },
}
#[derive(Clone, Copy, Debug)]
pub enum MovePosition {
    First,
    Previous,
    Next,
    Last,
}
pub(crate) fn move_index(count: usize, index: usize, position: MovePosition) -> usize {
    match position {
        MovePosition::First => 0,
        MovePosition::Previous => index.saturating_sub(1),
        MovePosition::Next => (index + 1).min(count.saturating_sub(1)),
        MovePosition::Last => count.saturating_sub(1),
    }
}
#[derive(Clone)]
struct TabDrag {
    name: String,
    label: SharedString,
}
impl Render for TabDrag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let name = self.name.clone();
        div().p_2().child(self.label.clone()).on_mouse_up_out(
            MouseButton::Left,
            move |event, window, cx| {
                let size = window.viewport_size();
                if event.position.x < px(0.)
                    || event.position.y < px(0.)
                    || event.position.x > size.width
                    || event.position.y > size.height
                {
                    cx.set_global(DragOutPosition(window.bounds().origin + event.position));
                    layout(LayoutAction::Detach(name.clone()), cx);
                }
            },
        )
    }
}
pub(crate) fn layout(action: LayoutAction, cx: &mut App) {
    let events = cx.global::<TabRouter>().0.clone();
    events.update(cx, |_, cx| cx.emit(action));
}

pub struct TabEvents;
impl EventEmitter<LayoutAction> for TabEvents {}
impl EventEmitter<NewNote> for TabEvents {}
impl EventEmitter<CloseTabs> for TabEvents {}
#[derive(Clone)]
pub struct OpenNote {
    pub icon: IconName,
    pub key: String,
    pub title: String,
    pub project: String,
    pub connection: String,
    pub position: String,
    pub dirty: bool,
}
pub struct TabRouter(
    pub Entity<TabEvents>,
    pub usize,
    pub Vec<OpenNote>,
    pub Vec<Vec<String>>,
);
impl Global for TabRouter {}
pub fn is_fixed(name: &str) -> bool {
    matches!(name, "navigation" | "ai-chat" | "properties" | "schema")
}
pub(crate) fn category(name: &str) -> CloseMode {
    if name.starts_with("note-") || name == "notebook" {
        return CloseMode::Notes;
    }
    match serde_json::from_str::<serde_json::Value>(name)
        .ok()
        .and_then(|v| {
            if v.get(0).and_then(|v| v.as_str()) != Some("data") {
                return None;
            }
            v.get(5).and_then(|v| v.as_str()).map(str::to_owned)
        })
        .as_deref()
    {
        Some("Grid") => CloseMode::Data,
        Some(_) => CloseMode::Structure,
        None => CloseMode::Current,
    }
}
pub(crate) struct DragOutPosition(pub Point<Pixels>);
impl Global for DragOutPosition {}
pub fn targets<T: AsRef<str> + Clone>(names: &[T], name: &str, mode: CloseMode) -> Vec<T> {
    if is_fixed(name) {
        return vec![];
    }
    let Some(index) = names.iter().position(|item| item.as_ref() == name) else {
        return vec![];
    };
    names
        .iter()
        .enumerate()
        .filter_map(|(i, name)| {
            let keep = match mode {
                CloseMode::Current => i == index,
                CloseMode::Others => i != index,
                CloseMode::Right => i > index,
                CloseMode::Left => i < index,
                CloseMode::All => true,
                CloseMode::Notes => matches!(category(name.as_ref()), CloseMode::Notes),
                CloseMode::Data => matches!(category(name.as_ref()), CloseMode::Data),
                CloseMode::Structure => matches!(category(name.as_ref()), CloseMode::Structure),
            };
            (keep && !is_fixed(name.as_ref())).then_some(name.clone())
        })
        .collect()
}
pub(crate) fn send(name: String, mode: CloseMode, cx: &mut App) {
    let events = cx.global::<TabRouter>().0.clone();
    events.update(cx, |_, cx| cx.emit(CloseTabs { name, mode }));
}
pub fn editor_menu(menu: PopupMenu, name: impl Into<String>, cx: &App) -> PopupMenu {
    let name = name.into();
    menu.item(
        PopupMenuItem::new(t(cx, "tabs.close.all"))
            .icon(IconName::Delete)
            .on_click(move |_, _, cx| send(name.clone(), CloseMode::All, cx)),
    )
}
pub(crate) fn title_width(_: &App) -> f32 {
    220.
}
pub fn title(
    name: impl Into<String>,
    icon: IconName,
    label: impl Into<SharedString>,
    cx: &App,
) -> AnyElement {
    let name = name.into();
    let close_name = name.clone();
    let activate_name = name.clone();
    let drop_name = name.clone();
    let label = label.into();
    let title = div()
        .id(SharedString::from(format!("tab-title-{name}")))
        .h_flex()
        .w_full()
        .min_w_0()
        .gap_1()
        .child(Icon::new(icon))
        .child(
            div()
                .max_w(px(title_width(cx)))
                .flex_1()
                .min_w(px(f32::from(cx.theme().font_size) * 3.))
                .truncate()
                .child(label.clone()),
        )
        .tooltip({
            let label = label.clone();
            move |window, cx| gpui_component::tooltip::Tooltip::new(label.clone()).build(window, cx)
        });
    if is_fixed(&name) {
        return title.into_any_element();
    }
    title
        .on_mouse_down(MouseButton::Left, move |_, _, cx| {
            layout(LayoutAction::Activate(activate_name.clone()), cx)
        })
        .on_drag(
            TabDrag {
                name: name.clone(),
                label,
            },
            |drag, _, _, cx| {
                cx.stop_propagation();
                cx.new(|_| drag.clone())
            },
        )
        .on_drop(move |drag: &TabDrag, _, cx| {
            layout(
                LayoutAction::Move {
                    from: drag.name.clone(),
                    to: drop_name.clone(),
                },
                cx,
            )
        })
        .child(
            Button::new(SharedString::from(format!("tab-close-{name}")))
                .w(px(16.))
                .h(px(16.))
                .ghost()
                .icon(IconName::Close)
                .tooltip(t(cx, "common.action.close"))
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    send(close_name.clone(), CloseMode::Current, cx);
                }),
        )
        .context_menu(move |menu, _, cx| close_menu(menu, name.clone(), cx))
        .into_any_element()
}
pub(crate) fn close_menu(mut menu: PopupMenu, name: String, cx: &App) -> PopupMenu {
    if !is_fixed(&name) {
        let detached_name = name.clone();
        menu = menu.item(
            PopupMenuItem::new(t(cx, "tabs.detach"))
                .icon(IconName::ExternalLink)
                .on_click(move |_, _, cx| layout(LayoutAction::Detach(detached_name.clone()), cx)),
        );
        let group = cx
            .try_global::<TabRouter>()
            .and_then(|r| r.3.iter().find(|g| g.contains(&name)));
        for (key, position, icon) in [
            ("tabs.move.first", MovePosition::First, IconName::ArrowLeft),
            (
                "tabs.move.previous",
                MovePosition::Previous,
                IconName::ArrowLeft,
            ),
            ("tabs.move.next", MovePosition::Next, IconName::ArrowRight),
            ("tabs.move.last", MovePosition::Last, IconName::ArrowRight),
        ] {
            let disabled = group
                .and_then(|g| {
                    g.iter()
                        .position(|n| n == &name)
                        .map(|i| move_index(g.len(), i, position) == i)
                })
                .unwrap_or(true);
            let name = name.clone();
            menu = menu.item(
                PopupMenuItem::new(t(cx, key))
                    .icon(icon)
                    .disabled(disabled)
                    .on_click(move |_, _, cx| {
                        layout(
                            LayoutAction::Reorder {
                                name: name.clone(),
                                position,
                            },
                            cx,
                        )
                    }),
            );
        }
        menu = menu.separator();
        for (key, left) in [("tabs.split.left", true), ("tabs.split.right", false)] {
            let name = name.clone();
            menu = menu.item(
                PopupMenuItem::new(t(cx, key))
                    .icon(if left {
                        IconName::ArrowLeft
                    } else {
                        IconName::ArrowRight
                    })
                    .on_click(move |_, _, cx| {
                        layout(
                            LayoutAction::Split {
                                name: name.clone(),
                                left,
                            },
                            cx,
                        )
                    }),
            );
        }
        let origin = name.clone();
        if cx.try_global::<TabRouter>().is_some_and(|r| r.1 > 1) {
            menu = menu
                .item(
                    PopupMenuItem::new(t(cx, "tabs.restore_single"))
                        .icon(IconName::Minimize)
                        .on_click(move |_, _, cx| {
                            layout(LayoutAction::Restore(origin.clone()), cx)
                        }),
                )
                .separator();
        }
    }
    for (label, icon, mode) in [
        ("common.action.close", IconName::Close, CloseMode::Current),
        ("tabs.close.others", IconName::Delete, CloseMode::Others),
        ("tabs.close.right", IconName::ArrowRight, CloseMode::Right),
        ("tabs.close.left", IconName::ArrowLeft, CloseMode::Left),
        ("tabs.close.all", IconName::Delete, CloseMode::All),
        ("tabs.close.notes", IconName::Delete, CloseMode::Notes),
        ("tabs.close.data", IconName::Delete, CloseMode::Data),
        (
            "tabs.close.structure",
            IconName::Delete,
            CloseMode::Structure,
        ),
    ] {
        let name = name.clone();
        menu = menu.item(
            PopupMenuItem::new(t(cx, label))
                .icon(icon)
                .on_click(move |_, _, cx| send(name.clone(), mode, cx)),
        );
    }
    menu
}
pub fn new_note_button(origin: impl Into<String>, cx: &App) -> Vec<Button> {
    let origin = origin.into();
    let restore_origin = origin.clone();
    let mut buttons = vec![
        Button::new("tab-new-note")
            .icon(IconName::Plus)
            .tooltip(t(cx, "notes.new"))
            .on_click(move |_, _, cx| {
                let events = cx.global::<TabRouter>().0.clone();
                events.update(cx, |_, cx| cx.emit(NewNote(origin.clone())));
            }),
    ];
    if cx.try_global::<TabRouter>().is_some_and(|r| r.1 > 1) {
        buttons.push(
            Button::new("tab-restore-single")
                .icon(IconName::Minimize)
                .tooltip(t(cx, "tabs.restore_single"))
                .on_click(move |_, _, cx| {
                    layout(LayoutAction::Restore(restore_origin.clone()), cx)
                }),
        );
    }
    buttons
}

pub(crate) fn draggable(
    name: String,
    label: SharedString,
    element: Stateful<Div>,
) -> Stateful<Div> {
    let activate = name.clone();
    let target = name.clone();
    element
        .on_mouse_down(MouseButton::Left, move |_, _, cx| {
            layout(LayoutAction::Activate(activate.clone()), cx)
        })
        .on_drag(TabDrag { name, label }, |drag, _, _, cx| {
            cx.stop_propagation();
            cx.new(|_| drag.clone())
        })
        .on_drop(move |drag: &TabDrag, _, cx| {
            layout(
                LayoutAction::Move {
                    from: drag.name.clone(),
                    to: target.clone(),
                },
                cx,
            )
        })
}

pub(crate) struct EmptyPane {
    pane: usize,
    focus: FocusHandle,
}
impl EmptyPane {
    pub fn new(pane: usize, cx: &mut Context<Self>) -> Self {
        Self {
            pane,
            focus: cx.focus_handle(),
        }
    }
}
impl EventEmitter<gpui_component::dock::PanelEvent> for EmptyPane {}
impl Focusable for EmptyPane {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}
impl gpui_component::dock::Panel for EmptyPane {
    fn panel_name(&self) -> &'static str {
        "empty-center"
    }
    fn title(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        t(cx, "tabs.empty")
    }
    fn closable(&self, _: &App) -> bool {
        false
    }
    fn zoomable(&self, _: &App) -> Option<gpui_component::dock::PanelControl> {
        None
    }
    fn toolbar_buttons(&mut self, _: &mut Window, cx: &mut Context<Self>) -> Option<Vec<Button>> {
        let mut buttons = new_note_button(format!("empty-center-{}", self.pane), cx);
        let pane = self.pane;
        buttons.push(
            Button::new("empty-close-pane")
                .icon(IconName::Close)
                .tooltip(t(cx, "tabs.close.pane"))
                .on_click(move |_, _, cx| layout(LayoutAction::ClosePane(pane), cx)),
        );
        Some(buttons)
    }
}
impl Render for EmptyPane {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let pane = self.pane;
        div()
            .id("empty-center-drop")
            .v_flex()
            .size_full()
            .justify_center()
            .items_center()
            .gap_2()
            .child(t(cx, "tabs.empty_hint"))
            .child(
                Button::new("empty-new-note")
                    .icon(IconName::Plus)
                    .label(t(cx, "notes.new"))
                    .on_click(move |_, _, cx| {
                        let events = cx.global::<TabRouter>().0.clone();
                        events.update(cx, |_, cx| cx.emit(NewNote(format!("empty-center-{pane}"))));
                    }),
            )
            .on_drop(move |drag: &TabDrag, _, cx| {
                layout(
                    LayoutAction::MoveTo {
                        name: drag.name.clone(),
                        pane,
                    },
                    cx,
                )
            })
    }
}

pub(crate) fn type_key(name: &str) -> &'static str {
    if name == "notebook" {
        return "tabs.type.other";
    }
    match category(name) {
        CloseMode::Notes => "tabs.type.notes",
        CloseMode::Data => "tabs.type.data",
        CloseMode::Structure => "tabs.type.structure",
        _ => "tabs.type.other",
    }
}
pub(crate) fn presentation_order(names: &[String]) -> Vec<String> {
    if names.len() < gpui_component::dock::TabPanel::AUTO_GROUP_THRESHOLD {
        return names.to_vec();
    }
    let mut groups = Vec::new();
    for n in names {
        let key = type_key(n);
        if key != "tabs.type.other" && !groups.contains(&key) {
            groups.push(key);
        }
    }
    let mut result = names.to_vec();
    result.sort_by_key(|n| {
        groups
            .iter()
            .position(|k| *k == type_key(n))
            .map(|i| i + 1)
            .unwrap_or(0)
    });
    result
}
pub(crate) fn opened_notes(
    mut menu: PopupMenu,
    origin: &str,
    window: &mut Window,
    cx: &mut App,
) -> PopupMenu {
    let notes = cx.global::<TabRouter>().2.clone();
    if let Some(current) = notes.iter().find(|n| n.key == origin) {
        menu = menu.label(t(cx, "tabs.group.current"));
        menu = opened_row(menu, current.clone(), origin, cx);
    }
    menu = menu.label(t(cx, "tabs.group.opened"));
    menu = page_submenu(
        menu,
        format!("{} ({})", t(cx, "tabs.type.all"), notes.len()),
        notes.clone(),
        origin.to_owned(),
        window,
        cx,
    );
    for key in [
        "tabs.type.notes",
        "tabs.type.data",
        "tabs.type.structure",
        "tabs.type.other",
    ] {
        let members = notes
            .iter()
            .filter(|n| n.key != origin && type_key(&n.key) == key)
            .cloned()
            .collect::<Vec<_>>();
        if members.is_empty() {
            continue;
        }
        let label = format!("{} ({})", t(cx, key), members.len());
        menu = page_submenu(menu, label, members, origin.to_owned(), window, cx);
    }
    menu.min_w(px(300.)).max_h(px(420.))
}
fn page_submenu(
    menu: PopupMenu,
    label: String,
    members: Vec<OpenNote>,
    origin: String,
    window: &mut Window,
    cx: &mut App,
) -> PopupMenu {
    let submenu = PopupMenu::build(window, cx, move |mut menu, window, cx| {
        let terms = members
            .iter()
            .map(|n| format!("{} {} {}", n.title, n.project, n.connection))
            .collect();
        for note in members.iter().cloned() {
            menu = opened_row(menu, note, &origin, cx);
        }
        menu.min_w(px(360.))
            .max_w(px(640.))
            .max_h(px(420.))
            .searchable(t(cx, "tabs.opened.search"), terms, window, cx)
    });
    menu.item(PopupMenuItem::submenu(label, submenu))
}
fn opened_row(mut menu: PopupMenu, note: OpenNote, origin: &str, cx: &App) -> PopupMenu {
    let current = note.key == origin;
    let key = note.key.clone();
    let project = if note.project.is_empty() {
        t(cx, "dbwork.ungrouped").to_string()
    } else {
        note.project
    };
    let info = format!("{} · {} · {}", note.title, project, note.connection);
    let row_id = key.clone();
    menu = menu.item(
        PopupMenuItem::element(move |_, cx| {
            let info = info.clone();
            div()
                .id(SharedString::from(format!("opened-note-{row_id}")))
                .tooltip(move |window, cx| {
                    gpui_component::tooltip::Tooltip::new(info.clone()).build(window, cx)
                })
                .h_flex()
                .items_center()
                .gap_2()
                .w(px(520.))
                .min_w_0()
                .text_sm()
                .child(Icon::new(note.icon.clone()))
                .child(div().flex_1().min_w_0().truncate().child(format!(
                    "{}{}",
                    if note.dirty { "● " } else { "" },
                    note.title
                )))
                .child(
                    div()
                        .w(px(110.))
                        .flex_shrink_0()
                        .truncate()
                        .text_color(cx.theme().muted_foreground)
                        .child(project.clone()),
                )
                .child(
                    div()
                        .w(px(38.))
                        .flex_shrink_0()
                        .text_color(cx.theme().muted_foreground)
                        .child(note.position.clone()),
                )
        })
        .checked(current)
        .on_click(move |_, window, cx| {
            let key = key.clone();
            window.defer(cx, move |_, cx| layout(LayoutAction::Select(key), cx));
        }),
    );

    menu
}

#[cfg(test)]
mod tests {
    #[::core::prelude::v1::test]
    fn grouped_order_preserves_members_and_close_direction() {
        let data_a = r#"["data","id","db","","a","Grid",1]"#.to_string();
        let data_b = r#"["data","id","db","","b","Grid",1]"#.to_string();
        let er = r#"["data","id","db","","a","Er",1]"#.to_string();
        let names = vec![
            "notebook".into(),
            data_a.clone(),
            "note-a".into(),
            er.clone(),
            data_b.clone(),
            "note-b".into(),
            "settings".into(),
            "note-c".into(),
        ];
        let ordered = super::presentation_order(&names);
        assert_eq!(
            ordered,
            vec![
                "notebook".to_string(),
                "settings".to_string(),
                data_a.clone(),
                data_b.clone(),
                "note-a".into(),
                "note-b".into(),
                "note-c".into(),
                er.clone()
            ]
        );
        assert_eq!(
            super::targets(&ordered, &data_b, super::CloseMode::Left),
            vec!["notebook".to_string(), "settings".to_string(), data_a]
        );
        assert_eq!(super::presentation_order(&names[..3]), names[..3]);
    }
    #[::core::prelude::v1::test]
    fn category_close_preserves_fixed_and_unrelated_tabs() {
        use super::*;
        let data = r#"["data","id","db","","t","Grid",1]"#;
        let er = r#"["data","id","db","","t","Er",1]"#;
        let names = ["navigation", "note-a", data, er, "settings", "ai-chat"];
        assert_eq!(targets(&names, data, CloseMode::Data), vec![data]);
        assert_eq!(targets(&names, data, CloseMode::Structure), vec![er]);
        assert_eq!(targets(&names, data, CloseMode::Notes), vec!["note-a"]);
    }
    #[::core::prelude::v1::test]
    fn move_positions_preserve_order_and_boundaries() {
        use super::{MovePosition::*, move_index};
        assert_eq!(move_index(4, 2, First), 0);
        assert_eq!(move_index(4, 2, Previous), 1);
        assert_eq!(move_index(4, 2, Next), 3);
        assert_eq!(move_index(4, 1, Last), 3);
        assert_eq!(move_index(4, 0, Previous), 0);
        assert_eq!(move_index(4, 3, Next), 3);
        let mut names = vec!["a", "b", "c", "d"];
        let item = names.remove(1);
        names.insert(move_index(4, 1, Last), item);
        assert_eq!(names, vec!["a", "c", "d", "b"]);
    }

    use super::*;
    #[::core::prelude::v1::test]
    fn closing_respects_order_and_boundaries() {
        let names = ["a", "b", "c"];
        assert_eq!(targets(&names, "b", CloseMode::Others), vec!["a", "c"]);
        assert_eq!(targets(&names, "b", CloseMode::Left), vec!["a"]);
        assert_eq!(targets(&names, "b", CloseMode::Right), vec!["c"]);
        assert!(targets(&names, "a", CloseMode::Left).is_empty());
        assert!(targets(&names, "c", CloseMode::Right).is_empty());
        assert!(targets(&names, "missing", CloseMode::Others).is_empty());
        assert_eq!(targets(&names, "b", CloseMode::All), names);
    }
    #[::core::prelude::v1::test]
    fn fixed_tools_never_close_even_in_bulk_requests() {
        let names = [
            "navigation",
            "notebook",
            "settings",
            "ai-chat",
            "properties",
            "schema",
        ];
        assert_eq!(
            targets(&names, "notebook", CloseMode::All),
            vec!["notebook", "settings"]
        );
        assert!(targets(&names, "ai-chat", CloseMode::All).is_empty());
        assert!(targets(&names, "navigation", CloseMode::Current).is_empty());
        assert!(targets::<&str>(&[], "notebook", CloseMode::All).is_empty());
    }
}
