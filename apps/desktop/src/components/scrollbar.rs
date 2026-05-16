use std::cell::Cell;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    AnyElement, App, Bounds, DispatchPhase, EntityId, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, ScrollHandle, StyleRefinement, canvas, div, point, px,
};

use crate::theme::theme;

/// Shared drag state for a scrollbar thumb.
///
/// `None` means idle; `Some(offset)` means the user is dragging and grabbed the
/// thumb at `offset` pixels from its top edge.
pub(crate) type ScrollbarDrag = Rc<Cell<Option<Pixels>>>;

/// Create a fresh scrollbar drag state.  Store this on your view struct and
/// pass a clone to [`render_scrollbar`] each frame.
pub(crate) fn new_scrollbar_drag() -> ScrollbarDrag {
    Rc::new(Cell::new(None))
}

/// Renders a vertical scrollbar overlay.
///
/// Place the returned element as a sibling of your scroll content inside a
/// `.relative()` container so that the absolute positioning works correctly.
///
/// # Arguments
///
/// * `scroll_handle` – the [`ScrollHandle`] attached to the scroll container
///   via `.track_scroll()`.
/// * `drag` – shared drag state created with [`new_scrollbar_drag`].
/// * `notify_id` – the [`EntityId`] to notify when the scroll position changes
///   (typically `cx.entity().entity_id()`).
pub(crate) fn render_scrollbar(
    scroll_handle: &ScrollHandle,
    drag: &ScrollbarDrag,
    notify_id: EntityId,
) -> AnyElement {
    let t = theme();

    let container_bounds = scroll_handle.bounds();
    let container_height = container_bounds.size.height;
    let max_scroll = scroll_handle.max_offset();
    let content_height = container_height + max_scroll.height;
    let current_offset_y = scroll_handle.offset().y; // negative while scrolled

    // Nothing to scroll – hide the scrollbar entirely.
    if content_height <= container_height || container_height <= px(0.) {
        return div().into_any_element();
    }

    // -- Thumb geometry ----------------------------------------------------------
    let thumb_ratio = container_height / content_height;
    let min_thumb = px(24.);
    let thumb_height = (container_height * thumb_ratio).max(min_thumb);
    let track_space = container_height - thumb_height;

    let scroll_fraction = if max_scroll.height > px(0.) {
        (-current_offset_y / max_scroll.height).clamp(0., 1.)
    } else {
        0.0
    };
    let thumb_top = track_space * scroll_fraction;

    let is_dragging = drag.get().is_some();

    // -- Clones for move closures -----------------------------------------------
    let drag_for_canvas = drag.clone();
    let handle_for_track = scroll_handle.clone();
    let handle_for_drag = scroll_handle.clone();

    div()
        .id("scrollbar-track")
        .absolute()
        .top(px(0.))
        .right(px(0.))
        .w(t.scrollbar_width)
        .h_full()
        .bg(t.scrollbar_track)
        .cursor(gpui::CursorStyle::Arrow)
        // Click on the track background → jump to that position.
        .on_mouse_down(
            MouseButton::Left,
            move |ev: &MouseDownEvent, _window: &mut gpui::Window, cx: &mut App| {
                let bounds = handle_for_track.bounds();
                let click_y = ev.position.y - bounds.origin.y;
                let fraction = (click_y / bounds.size.height).clamp(0., 1.);
                let max = handle_for_track.max_offset();
                handle_for_track.set_offset(point(px(0.), -(max.height * fraction)));
                cx.notify(notify_id);
            },
        )
        .child(
            div()
                .id("scrollbar-thumb")
                .absolute()
                .top(thumb_top)
                .left(px(0.))
                .w_full()
                .h(thumb_height)
                .rounded(px(3.))
                .bg(if is_dragging {
                    t.scrollbar_thumb_active
                } else {
                    t.scrollbar_thumb
                })
                .hover(|s: StyleRefinement| s.bg(theme().scrollbar_thumb_hover))
                .child(
                    canvas(
                        // prepaint – capture thumb bounds
                        |bounds: Bounds<Pixels>, _, _| bounds,
                        // paint – register global mouse listeners for the drag interaction
                        move |_bounds, thumb_bounds: Bounds<Pixels>, window, _cx| {
                            let drag = drag_for_canvas.clone();
                            let handle = handle_for_drag.clone();

                            // Mouse‑down on the thumb → start dragging.
                            window.on_mouse_event({
                                let drag = drag.clone();
                                move |ev: &MouseDownEvent,
                                      phase: DispatchPhase,
                                      _window: &mut gpui::Window,
                                      cx: &mut App| {
                                    if phase != DispatchPhase::Bubble {
                                        return;
                                    }
                                    if ev.button != MouseButton::Left {
                                        return;
                                    }
                                    if !thumb_bounds.contains(&ev.position) {
                                        return;
                                    }
                                    let offset_in_thumb = ev.position.y - thumb_bounds.origin.y;
                                    drag.set(Some(offset_in_thumb));
                                    cx.stop_propagation();
                                    cx.notify(notify_id);
                                }
                            });

                            // Mouse‑move while dragging → update scroll offset.
                            window.on_mouse_event({
                                let drag = drag.clone();
                                let handle = handle.clone();
                                move |ev: &MouseMoveEvent,
                                      phase: DispatchPhase,
                                      _window: &mut gpui::Window,
                                      cx: &mut App| {
                                    if phase != DispatchPhase::Bubble {
                                        return;
                                    }
                                    let Some(offset_in_thumb) = drag.get() else {
                                        return;
                                    };
                                    if !ev.dragging() {
                                        return;
                                    }
                                    let bounds = handle.bounds();
                                    let max = handle.max_offset();
                                    let track_h = bounds.size.height - thumb_height;
                                    if track_h <= px(0.) {
                                        return;
                                    }
                                    let thumb_y = ev.position.y - bounds.origin.y - offset_in_thumb;
                                    let fraction = (thumb_y / track_h).clamp(0., 1.);
                                    handle.set_offset(point(px(0.), -(max.height * fraction)));
                                    cx.notify(notify_id);
                                }
                            });

                            // Mouse‑up → end drag.
                            window.on_mouse_event({
                                let drag = drag.clone();
                                move |ev: &MouseUpEvent,
                                      phase: DispatchPhase,
                                      _window: &mut gpui::Window,
                                      cx: &mut App| {
                                    if phase != DispatchPhase::Bubble {
                                        return;
                                    }
                                    if ev.button != MouseButton::Left {
                                        return;
                                    }
                                    if drag.get().is_some() {
                                        drag.set(None);
                                        cx.notify(notify_id);
                                    }
                                }
                            });
                        },
                    )
                    .size_full(),
                ),
        )
        .into_any_element()
}
