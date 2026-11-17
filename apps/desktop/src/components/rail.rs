//! The rail: the scrollbar of a listing, which is also a way to navigate it.
//! It is always visible when the content scrolls. Its dashes mark where the
//! sections of the listing start (letters, years); the pointer over it shows
//! where a click would land, and a click goes there.

use std::cell::Cell;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    AnyElement, App, Bounds, DispatchPhase, EntityId, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, ScrollHandle, StyleRefinement, Window, canvas, div, point, px,
};
use tape_app::SectionMark;

use crate::theme::theme;

/// A dash closer than this to the one drawn before it is left out.
const MIN_DASH_GAP: Pixels = px(8.);
const MIN_THUMB_HEIGHT: Pixels = px(24.);
const THUMB_WIDTH: Pixels = px(6.);
/// The card showing where a click lands, about as tall as one line of text.
const CARD_HEIGHT: Pixels = px(26.);

#[derive(Default)]
struct RailCells {
    /// While the thumb is dragged: where on it (from its top) it was grabbed.
    drag: Cell<Option<Pixels>>,
    /// The window height of the pointer while it is over the rail.
    hover: Cell<Option<Pixels>>,
}

/// What a rail remembers between frames. Keep one per rail on the root and
/// pass it to [`Rail`] each frame: every rail has its own, as each one's
/// mouse handlers act while its state says so.
#[derive(Clone, Default)]
pub(crate) struct RailState(Rc<RailCells>);

/// The rail of every listing, whose state lives on the root.
#[derive(Default)]
pub(crate) struct Rails {
    pub tracks: RailState,
    pub albums: RailState,
    pub artists: RailState,
    pub tracklist: RailState,
}

/// A vertical rail over the scrolling content of `handle`: place it as a
/// sibling of the content inside a `.relative()` container as high as the
/// content, with at least a rail's width at the right of the content.
pub(crate) struct Rail<'a> {
    /// The handle attached to the scroll container.
    pub handle: &'a ScrollHandle,
    pub state: &'a RailState,
    /// What to notify when the rail changes (typically the root).
    pub notify_id: EntityId,
    /// The rows of the listing, as many as `marks` count; 0 for none: the
    /// rail is then only a scrollbar.
    pub rows: usize,
    /// How many rows share a line of the content: 1 for a list, the columns
    /// of a grid. The rail places them by line.
    pub per_line: usize,
    pub marks: &'a [SectionMark],
    /// The exact value at a row, when the UI has it.
    pub label_at: &'a dyn Fn(usize) -> Option<String>,
}

impl<'a> Rail<'a> {
    /// A rail that is only a scrollbar.
    pub(crate) fn plain(
        handle: &'a ScrollHandle,
        state: &'a RailState,
        notify_id: EntityId,
    ) -> Self {
        Self {
            handle,
            state,
            notify_id,
            rows: 0,
            per_line: 1,
            marks: &[],
            label_at: &|_| None,
        }
    }

    pub(crate) fn render(self) -> AnyElement {
        let t = theme();
        let height = self.handle.bounds().size.height;
        let max_offset = self.handle.max_offset().y;
        // Nothing to scroll: no rail.
        if max_offset <= px(0.) || height <= px(0.) {
            return div().into_any_element();
        }
        let content = height + max_offset;
        let per_line = self.per_line.max(1);
        let lines = self.rows.div_ceil(per_line);
        let (state, notify_id) = (self.state.clone(), self.notify_id);

        let thumb_height = (height * (height / content)).max(MIN_THUMB_HEIGHT);
        let scrolled = (-self.handle.offset().y / max_offset).clamp(0., 1.);
        let thumb_top = (height - thumb_height) * scrolled;
        let dragging = state.0.drag.get().is_some();
        let hover = state.0.hover.get().filter(|_| !dragging);

        let card = hover.and_then(|y| {
            let y = y - self.handle.bounds().origin.y;
            let row = row_at(y, height, lines) * per_line;
            let label = label_of(row, self.marks, self.label_at)?;
            let top = (y - CARD_HEIGHT / 2.).max(px(0.)).min(height - CARD_HEIGHT);
            Some(
                div()
                    .absolute()
                    .top(top)
                    .right(t.scrollbar_width + px(4.))
                    .max_w(px(240.))
                    .px(px(10.))
                    .py(px(4.))
                    .rounded_md()
                    .bg(t.bg_panel)
                    .border_1()
                    .border_color(t.border_modal)
                    .shadow_md()
                    .truncate()
                    .text_sm()
                    .text_color(t.text_primary)
                    .child(label),
            )
        });

        let handle = self.handle.clone();
        let click_handle = self.handle.clone();
        let click_state = state.clone();
        let (hover_state, leave_state) = (state.clone(), state.clone());

        div()
            .id("rail")
            .absolute()
            .top(px(0.))
            .right(px(0.))
            .w(t.scrollbar_width)
            .h_full()
            .bg(t.scrollbar_track)
            .cursor(gpui::CursorStyle::Arrow)
            .children(
                dash_ys(self.marks, per_line, lines, height)
                    .into_iter()
                    .map(|y| {
                        div()
                            .absolute()
                            .top(y)
                            .left(px(1.))
                            .w(px(5.))
                            .h(px(2.))
                            .bg(t.scrollbar_thumb_active)
                    }),
            )
            .on_mouse_move(
                move |event: &MouseMoveEvent, _: &mut Window, cx: &mut App| {
                    hover_state.0.hover.set(Some(event.position.y));
                    cx.notify(notify_id);
                },
            )
            .on_hover(move |hovered: &bool, _: &mut Window, cx: &mut App| {
                if !hovered {
                    leave_state.0.hover.set(None);
                    cx.notify(notify_id);
                }
            })
            // A click off the thumb goes to the row under the pointer.
            .on_mouse_down(
                MouseButton::Left,
                move |event: &MouseDownEvent, _: &mut Window, cx: &mut App| {
                    let bounds = click_handle.bounds();
                    let y = event.position.y - bounds.origin.y;
                    let max = click_handle.max_offset().y;
                    let offset =
                        click_offset(y, bounds.size.height, lines, max + bounds.size.height, max);
                    click_handle.set_offset(point(px(0.), -offset));
                    click_state.0.hover.set(None);
                    cx.notify(notify_id);
                },
            )
            .child(
                div()
                    .id("rail-thumb")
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
            .children(card)
            .into_any_element()
    }
}

/// The mouse handlers that drag the thumb, whose bounds are `thumb`.
fn drag_listeners(
    window: &mut Window,
    state: &RailState,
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
                drag.0.drag.set(Some(event.position.y - thumb.origin.y));
                cx.stop_propagation();
                cx.notify(notify_id);
            }
        },
    );
    // Move while dragging: scroll.
    let (drag, handle) = (state.clone(), handle.clone());
    window.on_mouse_event(
        move |event: &MouseMoveEvent, phase: DispatchPhase, _: &mut Window, cx: &mut App| {
            let Some(grabbed) = drag.0.drag.get() else {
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
                && drag.0.drag.take().is_some()
            {
                cx.notify(notify_id);
            }
        },
    );
}

/// The line at height `y` of a rail `height` high over `lines` lines.
fn row_at(y: Pixels, height: Pixels, lines: usize) -> usize {
    let fraction = (y / height).clamp(0., 1.);
    ((fraction * lines as f32) as usize).min(lines.saturating_sub(1))
}

/// Where a click at height `y` scrolls to: the line under it at the top,
/// within what scrolls (`max`, of `content` high); a plain scrollbar goes to
/// the same fraction of the way.
fn click_offset(y: Pixels, height: Pixels, lines: usize, content: Pixels, max: Pixels) -> Pixels {
    let fraction = (y / height).clamp(0., 1.);
    if lines == 0 {
        return max * fraction;
    }
    (content * (row_at(y, height, lines) as f32 / lines as f32)).min(max)
}

/// The heights of the dashes of `marks` on a rail `height` high: the share
/// of it of their row's line (`per_line` rows a line, `lines` lines),
/// leaving out a dash too close to the one before.
fn dash_ys(marks: &[SectionMark], per_line: usize, lines: usize, height: Pixels) -> Vec<Pixels> {
    let mut ys: Vec<Pixels> = Vec::new();
    for mark in marks.iter().filter(|_| lines > 0) {
        let line = mark.row / per_line.max(1);
        let y = height * (line as f32 / lines as f32);
        if ys.last().is_none_or(|last| y - *last >= MIN_DASH_GAP) {
            ys.push(y);
        }
    }
    ys
}

/// What the card shows for `row`: its exact value when known, else the
/// section it is in.
fn label_of(
    row: usize,
    marks: &[SectionMark],
    label_at: &dyn Fn(usize) -> Option<String>,
) -> Option<String> {
    label_at(row).or_else(|| {
        let section = marks.iter().rev().find(|mark| mark.row <= row)?;
        Some(section.label.clone())
    })
}

#[cfg(test)]
mod tests;
