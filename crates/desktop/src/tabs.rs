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
    Group(u64),
}
#[derive(Clone)]
pub struct CloseTabs {
    pub name: String,
    pub mode: CloseMode,
}
pub struct NewNote(pub String);
#[derive(Clone)]
pub enum LayoutAction {
    Tool(usize),
    Detach(String),
    Activate(String),
    Select(String),
    SelectGrouped(String),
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
                CloseMode::Group(_) => false,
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
        .child(if name == "utilities" {
            Icon::default().path("icons/tools-crossed.svg")
        } else if let Some(index) = name
            .strip_prefix("utility-")
            .and_then(|s| s.parse::<usize>().ok())
        {
            crate::assets::tool_icon(index)
        } else {
            Icon::new(icon)
        })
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
            let mut groups = gpui_component::dock::tab_groups(cx);
            if let Some(id) = groups.group(&drop_name).map(|g| g.id) {
                groups.assign(std::slice::from_ref(&drag.name), id);
            } else {
                for group in &mut groups.groups {
                    group.members.retain(|key| key != &drag.name);
                }
                groups.groups.retain(|g| !g.members.is_empty());
            }
            group_commit(groups, cx);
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
        menu = grouping_menu(menu, &name, cx);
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
    names.to_vec()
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
    let groups = gpui_component::dock::tab_groups(cx);
    for group in &groups.groups {
        let members = notes
            .iter()
            .filter(|n| n.key != origin && group.members.contains(&n.key))
            .cloned()
            .collect::<Vec<_>>();
        if !members.is_empty() {
            menu = page_submenu(
                menu,
                format!("{} ({})", group.name, members.len()),
                members,
                origin.to_owned(),
                window,
                cx,
            );
        }
    }
    let members = notes
        .iter()
        .filter(|n| n.key != origin && groups.group(&n.key).is_none())
        .cloned()
        .collect::<Vec<_>>();
    if !members.is_empty() {
        menu = page_submenu(
            menu,
            t(cx, "dbwork.ungrouped").to_string(),
            members,
            origin.to_owned(),
            window,
            cx,
        );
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
                .when(note.dirty, |row| {
                    row.bg(cx.theme().warning.opacity(0.14)).rounded_sm()
                })
                .child(Icon::new(note.icon.clone()))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .when(note.dirty, |title| {
                            title
                                .font_weight(gpui::FontWeight::BOLD)
                                .text_color(cx.theme().warning)
                        })
                        .child(format!(
                            "{}{}",
                            if note.dirty { "* " } else { "" },
                            note.title
                        )),
                )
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

fn group_commit(groups: gpui_component::dock::TabGroups, cx: &mut App) {
    cx.set_global(groups);
    cx.refresh_windows();
}
fn grouping_menu(mut menu: PopupMenu, name: &str, cx: &App) -> PopupMenu {
    let name = name.to_string();
    let key = name.clone();
    menu = menu.item(
        PopupMenuItem::new(t(cx, "tabs.group.new"))
            .on_click(move |_, window, cx| group_name_dialog(None, key.clone(), window, cx)),
    );
    let key = name.clone();
    menu = menu.item(PopupMenuItem::new(t(cx, "tabs.group.same_type")).on_click(
        move |_, _, cx| {
            let order = cx
                .global::<TabRouter>()
                .3
                .iter()
                .find(|g| g.contains(&key))
                .cloned()
                .unwrap_or_default();
            let keys = order
                .iter()
                .filter(|n| !is_fixed(n) && type_key(n) == type_key(&key))
                .cloned()
                .collect();
            let mut groups = gpui_component::dock::tab_groups(cx);
            groups.create(t(cx, type_key(&key)).to_string(), keys, &order);
            group_commit(groups, cx);
        },
    ));
    for group in gpui_component::dock::tab_groups(cx).groups {
        let id = group.id;
        let key = name.clone();
        menu = menu.item(
            PopupMenuItem::new(format!("{} · {}", t(cx, "tabs.group.join"), group.name)).on_click(
                move |_, _, cx| {
                    let mut g = gpui_component::dock::tab_groups(cx);
                    g.assign(std::slice::from_ref(&key), id);
                    if let Some(group) = g.groups.iter_mut().find(|g| g.id == id) {
                        group.collapsed = true;
                    }
                    group_commit(g, cx);
                },
            ),
        );
    }
    if let Some(group) = gpui_component::dock::tab_groups(cx).group(&name) {
        menu = group_menu(menu, group.id, cx);
    }
    menu.separator()
}
pub(crate) fn group_menu(mut menu: PopupMenu, id: u64, cx: &App) -> PopupMenu {
    let Some(group) = gpui_component::dock::tab_groups(cx)
        .groups
        .into_iter()
        .find(|g| g.id == id)
    else {
        return menu;
    };
    let key = group.members.first().cloned().unwrap_or_default();
    for key in group
        .members
        .iter()
        .filter(|key| cx.global::<TabRouter>().2.iter().any(|n| &n.key == *key))
    {
        let title = group_title(key, cx);
        let key = key.clone();
        let name = key.clone();
        menu = menu.item(PopupMenuItem::element(move |_, cx| {
            let icon = if name.starts_with("note-") {
                crate::assets::note_icon(2, cx)
            } else {
                Icon::new(
                    cx.global::<TabRouter>()
                        .2
                        .iter()
                        .find(|n| n.key == name)
                        .map(|n| n.icon.clone())
                        .unwrap_or(IconName::File),
                )
                .into_any_element()
            };
            let key = name.clone();
            div()
                .id(SharedString::from(format!("group-member-{name}")))
                .h_flex()
                .gap_2()
                .items_center()
                .child(icon)
                .child(title.clone())
                .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                    layout(LayoutAction::SelectGrouped(key.clone()), cx);
                })
        }));
    }
    menu = menu.separator();

    menu = menu.item(
        PopupMenuItem::new(t(cx, "tabs.group.rename"))
            .on_click(move |_, window, cx| group_name_dialog(Some(id), key.clone(), window, cx)),
    );
    menu = menu.item(PopupMenuItem::element(move |_, cx| {
        let selected = gpui_component::dock::tab_groups(cx)
            .groups
            .iter()
            .find(|g| g.id == id)
            .map(|g| g.color);
        div()
            .h_flex()
            .gap_2()
            .px_2()
            .py_1()
            .children(
                [
                    "tabs.group.teal",
                    "tabs.group.blue",
                    "tabs.group.purple",
                    "tabs.group.orange",
                    "tabs.group.pink",
                    "tabs.group.green",
                ]
                .iter()
                .enumerate()
                .map(|(color, label)| {
                    let tint = rgb(gpui_component::dock::TAB_GROUP_COLORS[color]);
                    div()
                        .id(SharedString::from(format!("group-color-{id}-{color}")))
                        .w(px(24.))
                        .h(px(24.))
                        .rounded_full()
                        .border_2()
                        .border_color(if selected == Some(color) {
                            tint.into()
                        } else {
                            cx.theme().transparent
                        })
                        .p(px(3.))
                        .child(div().size_full().rounded_full().bg(tint))
                        .tooltip({
                            let label = t(cx, label);
                            move |window, cx| {
                                gpui_component::tooltip::Tooltip::new(label.clone())
                                    .build(window, cx)
                            }
                        })
                        .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                            cx.stop_propagation();
                            let mut groups = gpui_component::dock::tab_groups(cx);
                            if let Some(g) = groups.groups.iter_mut().find(|g| g.id == id) {
                                g.color = color;
                            }
                            group_commit(groups, cx);
                        })
                }),
            )
            .into_any_element()
    }));
    menu = menu.item(
        PopupMenuItem::new(t(cx, "tabs.group.ungroup")).on_click(move |_, _, cx| {
            let mut g = gpui_component::dock::tab_groups(cx);
            g.groups.retain(|g| g.id != id);
            let original = g.original.clone();
            let panes = cx.global::<TabRouter>().3.clone();
            for pane in panes {
                for key in original.iter().filter(|k| pane.contains(k)).rev() {
                    layout(
                        LayoutAction::Reorder {
                            name: key.clone(),
                            position: MovePosition::First,
                        },
                        cx,
                    );
                }
            }
            group_commit(g, cx);
        }),
    );
    menu.item(
        PopupMenuItem::new(t(cx, "tabs.group.close")).on_click(move |_, _, cx| {
            let g = gpui_component::dock::tab_groups(cx);
            if let Some(g) = g.groups.iter().find(|g| g.id == id)
                && let Some(key) = g.members.first()
            {
                send(key.clone(), CloseMode::Group(id), cx);
            }
        }),
    )
}
fn group_name_dialog(id: Option<u64>, key: String, window: &mut Window, cx: &mut App) {
    use gpui_component::{
        WindowExt,
        input::{Input, InputState},
    };
    let groups = gpui_component::dock::tab_groups(cx);
    let value = id
        .and_then(|id| groups.groups.iter().find(|g| g.id == id))
        .map(|g| g.name.clone())
        .unwrap_or_else(|| t(cx, type_key(&key)).to_string());
    let input = cx.new(|cx| InputState::new(window, cx).default_value(value));
    window.open_dialog(cx, move |dialog, _, cx| {
        let field = input.clone();
        let key = key.clone();
        dialog
            .title(t(cx, "tabs.group.name"))
            .child(Input::new(&input).cleanable(true))
            .footer(move |_, _, _, cx| {
                let field = field.clone();
                let key = key.clone();
                vec![
                    crate::feedback::footer_actions()
                        .child(crate::feedback::close_button(cx))
                        .child(
                            Button::new("save-tab-group")
                                .primary()
                                .label(t(cx, "feedback.confirm"))
                                .on_click(move |_, window, cx| {
                                    let name = field
                                        .read(cx)
                                        .value()
                                        .trim()
                                        .chars()
                                        .take(40)
                                        .collect::<String>();
                                    if name.is_empty() {
                                        return;
                                    }
                                    let mut groups = gpui_component::dock::tab_groups(cx);
                                    if let Some(id) = id {
                                        if let Some(g) =
                                            groups.groups.iter_mut().find(|g| g.id == id)
                                        {
                                            g.name = name;
                                        }
                                    } else {
                                        let order = cx
                                            .global::<TabRouter>()
                                            .3
                                            .iter()
                                            .find(|g| g.contains(&key))
                                            .cloned()
                                            .unwrap_or_default();
                                        groups.create(name, vec![key.clone()], &order);
                                    }
                                    group_commit(groups, cx);
                                    window.close_dialog(cx);
                                }),
                        )
                        .into_any_element(),
                ]
            })
    });
}

pub(crate) fn group_title(key: &str, cx: &App) -> String {
    cx.try_global::<TabRouter>()
        .and_then(|r| r.2.iter().find(|n| n.key == key))
        .map(|n| n.title.clone())
        .unwrap_or_else(|| key.to_string())
}

#[cfg(test)]
mod tests {
    #[::core::prelude::v1::test]
    fn ungrouped_tabs_preserve_original_order() {
        let names = (0..12).map(|i| format!("note-{i}")).collect::<Vec<_>>();
        assert_eq!(super::presentation_order(&names), names);
        let mut groups = gpui_component::dock::TabGroups::default();
        let id = groups.create(
            "Compare".into(),
            vec![names[1].clone(), names[5].clone()],
            &names,
        );
        let order = groups.ordered(&names);
        assert_eq!(&order[1..3], &[names[1].clone(), names[5].clone()]);
        groups.assign(&[names[7].clone()], id);
        assert_eq!(groups.group(&names[7]).unwrap().id, id);
        groups.groups.clear();
        assert_eq!(groups.ordered(&names), names);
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
