//! A plain scrollbar for a scrolling area that is not a catalog listing
//! (the playback queue): a thumb to drag, a click on the track to jump.

use std::cell::Cell;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    AnyElement, App, Bounds, DispatchPhase, EntityId, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, ScrollHandle, StyleRefinement, Window, canvas, div, point, px,
};

use crate::theme::theme;

const MIN_THUMB_HEIGHT: Pixels = px(24.);
const THUMB_WIDTH: Pixels = px(6.);

/// What a scrollbar remembers between frames: where on the thumb (from its
/// top) it is grabbed while dragged. Keep one per scrollbar.
#[derive(Clone, Default)]
pub(crate) struct ScrollbarState(Rc<Cell<Option<Pixels>>>);

/// A scrollbar at the right edge of the scrolling content of `handle`: place
/// it as a sibling of the content inside a `.relative()` container as high as
/// the content.
pub(crate) struct Scrollbar<'a> {
    pub handle: &'a ScrollHandle,
    pub state: &'a ScrollbarState,
    /// What to notify when the scrollbar changes (typically the root).
    pub notify_id: EntityId,
}

impl Scrollbar<'_> {
    pub(crate) fn render(self) -> AnyElement {
        let t = theme();
        let height = self.handle.bounds().size.height;
        let max_offset = self.handle.max_offset().y;
        // Nothing to scroll: no scrollbar.
        if max_offset <= px(0.) || height <= px(0.) {
            return div().into_any_element();
        }
        let notify_id = self.notify_id;
        let thumb_height = (height * (height / (height + max_offset))).max(MIN_THUMB_HEIGHT);
        let scrolled = (-self.handle.offset().y / max_offset).clamp(0., 1.);
        let thumb_top = (height - thumb_height) * scrolled;
        let dragging = self.state.0.get().is_some();

        let handle = self.handle.clone();
        let click_handle = self.handle.clone();
        let state = self.state.clone();

        div()
            .id("scrollbar")
            .absolute()
            .top(px(0.))
            .right(px(0.))
            .w(t.scrollbar_width)
            .h_full()
            .bg(t.scrollbar_track)
            .cursor(gpui::CursorStyle::Arrow)
            // A click off the thumb goes to the same share of the way.
            .on_mouse_down(
                MouseButton::Left,
                move |event: &MouseDownEvent, _: &mut Window, cx: &mut App| {
                    let bounds = click_handle.bounds();
                    let fraction =
                        ((event.position.y - bounds.origin.y) / bounds.size.height).clamp(0., 1.);
                    let offset = click_handle.max_offset().y * fraction;
                    click_handle.set_offset(point(px(0.), -offset));
                    cx.notify(notify_id);
                },
            )
            .child(
                div()
                    .id("scrollbar-thumb")
                    .absolute()
                    .top(thumb_top)
                    .right(px(1.))
                    .w(THUMB_WIDTH)
                    .h(thumb_height)
                    .rounded(px(3.))
                    .bg(if dragging {
                        t.scrollbar_thumb_active
                    } else {
                        t.scrollbar_thumb
                    })
                    .hover(|style: StyleRefinement| style.bg(theme().scrollbar_thumb_hover))
                    .child(
                        canvas(
                            |bounds: Bounds<Pixels>, _, _| bounds,
                            move |_, thumb_bounds: Bounds<Pixels>, window, _| {
                                drag_listeners(
                                    window,
                                    &state,
                                    &handle,
                                    thumb_bounds,
                                    thumb_height,
                                    notify_id,
                                );
                            },
                        )
                        .size_full(),
                    ),
            )
            .into_any_element()
    }
}

/// The mouse handlers that drag the thumb, whose bounds are `thumb`.
fn drag_listeners(
    window: &mut Window,
    state: &ScrollbarState,
    handle: &ScrollHandle,
    thumb: Bounds<Pixels>,
    thumb_height: Pixels,
    notify_id: EntityId,
) {
    // Press on the thumb: start dragging.
    let drag = state.clone();
    window.on_mouse_event(
        move |event: &MouseDownEvent, phase: DispatchPhase, _: &mut Window, cx: &mut App| {
            if phase == DispatchPhase::Bubble
                && event.button == MouseButton::Left
                && thumb.contains(&event.position)
            {
                drag.0.set(Some(event.position.y - thumb.origin.y));
                cx.stop_propagation();
                cx.notify(notify_id);
            }
        },
    );
    // Move while dragging: scroll.
    let (drag, handle) = (state.clone(), handle.clone());
    window.on_mouse_event(
        move |event: &MouseMoveEvent, phase: DispatchPhase, _: &mut Window, cx: &mut App| {
            let Some(grabbed) = drag.0.get() else {
                return;
            };
            let bounds = handle.bounds();
            let space = bounds.size.height - thumb_height;
            if phase == DispatchPhase::Bubble && event.dragging() && space > px(0.) {
                let top = event.position.y - bounds.origin.y - grabbed;
                let scrolled = (top / space).clamp(0., 1.);
                handle.set_offset(point(px(0.), -(handle.max_offset().y * scrolled)));
                cx.notify(notify_id);
            }
        },
    );
    // Release: end the drag.
    let drag = state.clone();
    window.on_mouse_event(
        move |event: &MouseUpEvent, phase: DispatchPhase, _: &mut Window, cx: &mut App| {
            if phase == DispatchPhase::Bubble
                && event.button == MouseButton::Left
                && drag.0.take().is_some()
            {
                cx.notify(notify_id);
            }
        },
    );
}
