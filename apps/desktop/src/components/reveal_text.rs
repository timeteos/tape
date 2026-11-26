//! A cell whose text is cut to fit and, while the pointer is over it, shows
//! in full on top of the cells that follow it.
//!
//! The full line is a deferred draw, so it paints over the cells laid out
//! after this one, clipped to what clips the cell's parent (a list's
//! viewport). It has no hitbox: the row under it keeps its clicks, and
//! moving onto a covered cell shows that cell instead. It takes the text
//! style of the cell's parent, not the cell's own.
//!
//! Only a cell whose text is cut, with the pointer inside its visible part,
//! lays out its line. Whether the cell is hovered (not under a menu or a
//! modal) is only known when painting: gpui tests the pointer against the
//! frame's hitboxes between prepaint and paint. The line is painted then,
//! and not while something is dragged, as gpui does for hover styles.

use gpui::{
    AnyElement, App, AvailableSpace, Bounds, DispatchPhase, Element, GlobalElementId, Hitbox,
    HitboxBehavior, InspectorElementId, IntoElement, LayoutId, MouseMoveEvent, ParentElement,
    Pixels, Rgba, SharedString, Size, Styled, Window, div, linear_color_stop, linear_gradient, px,
};

/// Solid background after the full text, then a fade to the cells it covers.
const GAP: Pixels = px(16.);
const FADE: Pixels = px(32.);

pub(crate) struct RevealText {
    cell: AnyElement,
    text: SharedString,
    background: Rgba,
}

/// `cell` shows `text` cut to its width; the full line is painted on
/// `background`.
pub(crate) fn reveal_text(
    cell: impl IntoElement,
    text: impl Into<SharedString>,
    background: Rgba,
) -> RevealText {
    RevealText {
        cell: cell.into_any_element(),
        text: text.into(),
        background,
    }
}

impl IntoElement for RevealText {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl Element for RevealText {
    type RequestLayoutState = ();
    type PrepaintState = Hitbox;

    fn id(&self) -> Option<gpui::ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.cell.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Hitbox {
        self.cell.prepaint(window, cx);
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        let visible = window.content_mask().bounds.intersect(&bounds);
        if !visible.contains(&window.mouse_position()) {
            return hitbox;
        }
        let mut line = WhileHovered {
            // A gap, then a fade, between the text and the cells it covers.
            line: div()
                .flex()
                .child(
                    div()
                        .pr(GAP)
                        .bg(self.background)
                        .whitespace_nowrap()
                        .child(self.text.clone()),
                )
                .child(div().w(FADE).flex_none().bg(linear_gradient(
                    90.,
                    linear_color_stop(self.background, 0.),
                    linear_color_stop(
                        Rgba {
                            a: 0.,
                            ..self.background
                        },
                        1.,
                    ),
                )))
                .into_any_element(),
            hitbox: hitbox.clone(),
        }
        .into_any_element();
        let size = line.layout_as_root(
            Size::new(AvailableSpace::MaxContent, AvailableSpace::MaxContent),
            window,
            cx,
        );
        // A text that fits shows whole already.
        if size.width - GAP - FADE > bounds.size.width {
            window.defer_draw(line, bounds.origin, 0, Some(window.content_mask()));
        }
        hitbox
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut (),
        hitbox: &mut Hitbox,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.cell.paint(window, cx);
        // Draw again when the pointer comes onto the cell or leaves it.
        let hovered = hitbox.is_hovered(window);
        let hitbox = hitbox.clone();
        let view = window.current_view();
        window.on_mouse_event(move |_: &MouseMoveEvent, phase, window, cx| {
            if phase == DispatchPhase::Capture && hitbox.is_hovered(window) != hovered {
                cx.notify(view);
            }
        });
    }
}

/// The full line, painted only while the pointer is on `hitbox`.
struct WhileHovered {
    line: AnyElement,
    hitbox: Hitbox,
}

impl IntoElement for WhileHovered {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl Element for WhileHovered {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<gpui::ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.line.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.line.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut (),
        _prepaint: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        if !cx.has_active_drag() && self.hitbox.is_hovered(window) {
            self.line.paint(window, cx);
        }
    }
}
