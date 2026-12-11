use gpui::{prelude::*, *};
use std::{cell::RefCell, rc::Rc};

struct FloatingToolbar {
    element: AnyElement,
    bounds: Bounds<Pixels>,
    offset: Point<Pixels>,
}

type ToolbarSlot = Rc<RefCell<Option<FloatingToolbar>>>;

pub(super) struct StickyToolbar {
    element: Option<AnyElement>,
    floating: ToolbarSlot,
}

impl StickyToolbar {
    pub(super) fn new(toolbar: impl IntoElement) -> Self {
        let mut toolbar = div().w_full().min_w_0().child(toolbar);
        toolbar.interactivity().block_mouse_except_scroll();
        Self {
            element: Some(toolbar.into_any_element()),
            floating: Rc::default(),
        }
    }

    pub(super) fn overlay(&self, background: Hsla, border: Hsla) -> impl IntoElement + use<> {
        let floating = self.floating.clone();
        // Paint after the editor and results, inside the same List clip. Popovers
        // opened from this toolbar can still use GPUI's deferred drawing layer.
        canvas(
            move |bottom, window, cx| {
                let mut toolbar = floating.borrow_mut().take()?;
                let top = window.content_mask().bounds.top();
                let y = top.min(bottom.origin.y - toolbar.bounds.size.height);
                let shift = (y - toolbar.bounds.top()).max(px(0.));
                toolbar.bounds.origin.y += shift;
                if toolbar.bounds.bottom() <= top {
                    return None;
                }
                toolbar.offset.y += shift;
                toolbar.element.prepaint_at(toolbar.offset, window, cx);
                Some(toolbar)
            },
            move |_, toolbar, window, cx| {
                if let Some(mut toolbar) = toolbar {
                    window.paint_quad(fill(toolbar.bounds, background));
                    let bottom = Bounds::new(
                        point(toolbar.bounds.left(), toolbar.bounds.bottom() - px(1.)),
                        size(toolbar.bounds.size.width, px(1.)),
                    );
                    window.paint_quad(fill(bottom, border));
                    toolbar.element.paint(window, cx);
                }
            },
        )
        .absolute()
        .bottom(px(1.))
        .left_0()
        .size_0()
    }
}

impl IntoElement for StickyToolbar {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl Element for StickyToolbar {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (
            self.element.as_mut().unwrap().request_layout(window, cx),
            (),
        )
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        if bounds.top() < window.content_mask().bounds.top() {
            *self.floating.borrow_mut() = Some(FloatingToolbar {
                element: self.element.take().unwrap(),
                bounds,
                offset: window.element_offset(),
            });
        } else {
            self.element.as_mut().unwrap().prepaint(window, cx);
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(element) = &mut self.element {
            element.paint(window, cx);
        }
    }
}
