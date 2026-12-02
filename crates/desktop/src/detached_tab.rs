//! A second window renders the original panel entity; closing returns it to the owner.
use super::*;
struct DetachedTab {
    _owner_observer: Option<Subscription>,
    panel: AnyView,
    title: SharedString,
    owner: WeakEntity<Workspace>,
    main: AnyWindowHandle,
    name: String,
}
fn return_tab(owner: WeakEntity<Workspace>, main: AnyWindowHandle, name: String, cx: &mut App) {
    cx.defer(move |cx| {
        let _ = main.update(cx, |_, window, cx| {
            let _ = owner.update(cx, |this, cx| {
                if this.detached.remove(&name).is_some() {
                    this.mark_note_detached(&name, false, cx);
                    this.rebuild_center(window, cx);
                    this.select_note(&name, window, cx);
                    this.sync_open_notes(cx);
                    window.activate_window();
                }
            });
        });
    });
}
impl Render for DetachedTab {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let owner = self.owner.clone();
        let main = self.main;
        let name = self.name.clone();
        let close_owner = self.owner.clone();
        let close_name = self.name.clone();
        div()
            .relative()
            .size_full()
            .v_flex()
            .bg(cx.theme().background)
            .child(
                TitleBar::new()
                    .on_close_window(move |_, window, cx| {
                        if window.has_active_dialog(cx)
                            || close_owner
                                .read_with(cx, |this, cx| this.detached_busy(&close_name, cx))
                                .unwrap_or(false)
                        {
                            crate::feedback::error(t(cx, "tabs.detach_busy"), cx);
                            return;
                        }
                        return_tab(close_owner.clone(), main, close_name.clone(), cx);
                        window.remove_window();
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .text_ellipsis()
                            .child(self.title.clone()),
                    )
                    .child(
                        Button::new("return-tab")
                            .ghost()
                            .label(t(cx, "tabs.return_main"))
                            .on_click(move |_, window, cx| {
                                if window.has_active_dialog(cx)
                                    || owner
                                        .read_with(cx, |this, cx| this.detached_busy(&name, cx))
                                        .unwrap_or(false)
                                {
                                    crate::feedback::error(t(cx, "tabs.detach_busy"), cx);
                                    return;
                                }
                                let owner = owner.clone();
                                let name = name.clone();
                                return_tab(owner, main, name, cx);
                                window.remove_window();
                            }),
                    ),
            )
            .child(div().flex_1().min_h_0().child(self.panel.clone()))
            .children(Root::render_dialog_layer(window, cx))
            .children(Root::render_notification_layer(window, cx))
    }
}
impl Workspace {
    pub(super) fn mark_note_detached(&self, name: &str, detached: bool, cx: &mut App) {
        if let Some(note) = self.note_panels.get(name).cloned().or_else(|| {
            self.note_views
                .get(name)
                .map(|view| view.read(cx).owner.clone())
        }) {
            note.update(cx, |note, cx| note.mark_detached(detached, cx));
        }
    }

    fn detached_busy(&self, name: &str, cx: &App) -> bool {
        self.table_panels
            .get(name)
            .is_some_and(|panel| panel.read(cx).transfer_busy())
            || self
                .note_panels
                .get(name)
                .is_some_and(|note| note.read(cx).transfer_busy(cx))
            || self
                .note_views
                .get(name)
                .is_some_and(|view| view.read(cx).owner.read(cx).transfer_busy(cx))
    }

    pub(super) fn detach_tab(&mut self, name: String, window: &mut Window, cx: &mut Context<Self>) {
        let drag_position = cx.try_global::<crate::tabs::DragOutPosition>().map(|p| p.0);
        if drag_position.is_some() {
            cx.remove_global::<crate::tabs::DragOutPosition>();
        }
        if crate::tabs::is_fixed(&name) || !self.center_order.contains(&name) {
            return;
        }
        if let Some(handle) = self.detached.get(&name).copied() {
            let _ = handle.update(cx, |_, window, _| window.activate_window());
            return;
        }
        if self.detached_busy(&name, cx) || window.has_active_dialog(cx) {
            crate::feedback::error(t(cx, "tabs.detach_busy"), cx);
            return;
        }
        if !self.note_panels.contains_key(&name)
            && !self.note_views.contains_key(&name)
            && !self
                .table_panels
                .get(&name)
                .is_some_and(|panel| panel.read(cx).can_detach())
        {
            crate::feedback::error(t(cx, "tabs.detach_unsupported"), cx);
            return;
        }
        let Some(panel) = self.panel_for(&name, cx) else {
            return;
        };
        let title = cx
            .global::<TabRouter>()
            .2
            .iter()
            .find(|tab| tab.key == name)
            .map(|tab| tab.title.clone())
            .unwrap_or_else(|| "TurboDBNote".into());
        let owner = cx.entity().downgrade();
        let main = window.window_handle();
        let return_name = name.clone();
        let return_owner = owner.clone();
        let key = name.clone();
        let bounds = if let Some(position) = drag_position {
            Bounds {
                origin: position - point(px(20.), px(20.)),
                size: size(px(1000.), px(720.)),
            }
        } else {
            Bounds::centered(None, size(px(1000.), px(720.)), cx)
        };
        let result = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitleBar::title_bar_options()),
                ..Default::default()
            },
            move |window, cx| {
                let host = cx.new(|cx| DetachedTab {
                    _owner_observer: owner.upgrade().map(|workspace| {
                        cx.observe(&workspace, |this: &mut DetachedTab, _, cx| {
                            if let Some(title) = cx
                                .global::<TabRouter>()
                                .2
                                .iter()
                                .find(|tab| tab.key == this.name)
                                .map(|tab| SharedString::from(tab.title.clone()))
                                && title != this.title
                            {
                                this.title = title;
                                cx.notify();
                            }
                        })
                    }),
                    panel: panel.view(),
                    title: title.into(),
                    owner,
                    main,
                    name,
                });
                window.on_window_should_close(cx, move |window, cx| {
                    if window.has_active_dialog(cx)
                        || return_owner
                            .read_with(cx, |this, cx| this.detached_busy(&return_name, cx))
                            .unwrap_or(false)
                    {
                        crate::feedback::error(t(cx, "tabs.detach_busy"), cx);
                        return false;
                    }

                    let owner = return_owner.clone();
                    let name = return_name.clone();
                    return_tab(owner, main, name, cx);
                    true
                });
                cx.new(|cx| Root::new(host, window, cx))
            },
        );
        match result {
            Ok(handle) => {
                self.mark_note_detached(&key, true, cx);
                self.detached.insert(key, handle.into());
            }
            Err(_) => crate::feedback::error(t(cx, "tabs.detach_failed"), cx),
        }
        self.rebuild_center(window, cx);
        self.sync_open_notes(cx);
    }
}
