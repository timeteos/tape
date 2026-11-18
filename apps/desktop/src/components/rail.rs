//! The rail of a catalog listing: ticks along one edge of its scrolling
//! area, vertically centered. Tick `i` stands for row `i * step` and sits at
//! that row's share of the rail's height. The tick of the first row on screen
//! is drawn larger. The pointer over the rail grows the ticks near it, like a
//! dock, and shows a card with the label of the nearest one; a click, or a
//! press and drag, puts the nearest tick's row at the top.

use std::cell::Cell;
use std::f32::consts::PI;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    AnyElement, App, Bounds, DispatchPhase, EntityId, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, ScrollHandle, Window, canvas, div, point, px,
};
use tape_app::{ListingRail, RailSide, SortValue};

use crate::helpers::format_seconds;
use crate::theme::theme;

/// The width of the area that reacts to the pointer.
pub(crate) const HIT_WIDTH: Pixels = px(20.);
const TICK_HEIGHT: Pixels = px(2.);
const TICK_WIDTH: Pixels = px(6.);
const CURRENT_TICK_WIDTH: Pixels = px(10.);
/// How much wider the tick under the pointer gets.
const MAX_GROWTH: Pixels = px(10.);
/// The ticks this far (in ticks) from the pointer, and farther, do not grow.
const SPREAD: f32 = 3.;
/// The share of the scrolling area's height the rail takes.
const HEIGHT_SHARE: f32 = 0.8;
/// The card showing a tick's label, about as tall as one line of text.
const CARD_HEIGHT: Pixels = px(26.);
/// A longer label is cut.
const CARD_MAX_WIDTH: Pixels = px(240.);

/// The side gutters of the catalog column, each [`HIT_WIDTH`] wide: the rail
/// lives in the one on its side (over the inset of the `uniform_list` or
/// grid, which spans the full width so the wheel scrolls over the gutters
/// too), the other stays empty, so the column is symmetric whichever side
/// the rail is on. Everything else (rows, separators, backgrounds, headers)
/// goes between the gutters: lists and grids take `inset(HIT_WIDTH)`, other
/// content `catalog_gutters` inside its scroll area. They are also
/// what keeps those out of the window's rounded corners, which GPUI does not
/// clip children to: a gutter is wider than the corner radius.
pub(crate) fn catalog_gutters<E: Styled>(element: E) -> E {
    element.px(HIT_WIDTH)
}

fn on_side<E: Styled>(element: E, side: RailSide, offset: Pixels) -> E {
    match side {
        RailSide::Left => element.left(offset),
        RailSide::Right => element.right(offset),
    }
}

#[derive(Default)]
struct RailCells {
    /// The window height of the pointer while it is over the rail or pressed.
    hover: Cell<Option<Pixels>>,
    /// Whether the rail is pressed: the pointer then scrubs along it.
    scrubbing: Cell<bool>,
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
}

/// The rail over the scrolling content of `handle`: place it as a sibling of
/// the content inside a `.relative()` container exactly as large as the
/// content, with at least [`HIT_WIDTH`] of room on the rail's side.
pub(crate) struct Rail<'a> {
    pub side: RailSide,
    /// The handle attached to the scroll container.
    pub handle: &'a ScrollHandle,
    pub state: &'a RailState,
    /// What to notify when the rail changes (typically the root).
    pub notify_id: EntityId,
    pub rail: &'a ListingRail,
    /// The rows of the listing.
    pub total: usize,
    /// How many rows share a line of the content: 1 for a list, the columns
    /// of a grid.
    pub per_line: usize,
    /// The height of a line of the content, with its gap.
    pub line_height: Pixels,
    /// The space before the first line of the content.
    pub top_padding: Pixels,
}

/// Where a jump of the rail goes: what the mouse handlers need.
#[derive(Clone)]
struct Jump {
    handle: ScrollHandle,
    step: usize,
    total: usize,
    ticks: usize,
    per_line: usize,
    line_height: Pixels,
    top_padding: Pixels,
}

impl Jump {
    /// Put the row of the tick nearest to `y` (from the rail's top, on a
    /// rail `height` high) at the top.
    fn to(&self, y: Pixels, height: Pixels) {
        let tick = nearest_tick(y, self.step, self.total, height, self.ticks);
        let max = self.handle.max_offset().y;
        let offset = line_offset(
            tick * self.step,
            self.per_line,
            self.line_height,
            self.top_padding,
            max,
        );
        self.handle.set_offset(point(px(0.), -offset));
    }
}

impl Rail<'_> {
    pub(crate) fn render(self) -> AnyElement {
        let t = theme();
        let area = self.handle.bounds();
        let max_offset = self.handle.max_offset().y;
        let ticks = &self.rail.ticks;
        // Nothing to scroll: no rail.
        if max_offset <= px(0.) || area.size.height <= px(0.) || ticks.is_empty() || self.total == 0
        {
            self.state.0.hover.set(None);
            self.state.0.scrubbing.set(false);
            return div().into_any_element();
        }
        let step = self.rail.step.max(1);
        let height = area.size.height * HEIGHT_SHARE;
        let top = (area.size.height - height) / 2.;
        let per_line = self.per_line.max(1);

        let first = first_row(
            -self.handle.offset().y - self.top_padding,
            self.line_height,
            per_line,
        );
        let current = current_tick(first, step, ticks.len());
        // The pointer's height from the rail's top.
        let pointer = self.state.0.hover.get().map(|y| y - area.origin.y - top);
        let spacing = height * (step as f32 / self.total as f32);

        let tick_divs = ticks.iter().enumerate().map(|(i, _)| {
            let y = tick_y(i, step, self.total, height);
            let base = if i == current {
                CURRENT_TICK_WIDTH
            } else {
                TICK_WIDTH
            };
            let growth = pointer.map_or(0., |pointer| magnification((y - pointer) / spacing));
            div()
                .absolute()
                .top(y - TICK_HEIGHT / 2.)
                .map(|tick| on_side(tick, self.side, px(2.)))
                .w(base + MAX_GROWTH * growth)
                .h(TICK_HEIGHT)
                .bg(if i == current {
                    t.text_secondary
                } else {
                    t.scrollbar_thumb_active
                })
        });

        let card = pointer.and_then(|pointer| {
            let tick = nearest_tick(pointer, step, self.total, height, ticks.len());
            let label = tick_label(ticks[tick].as_ref()?);
            let y = tick_y(tick, step, self.total, height);
            // The card is as wide as its label, up to the box it is in: an
            // absolute element is laid out within its parent, the rail,
            // whose width would leave it none.
            let card = div()
                .absolute()
                .top(y - CARD_HEIGHT / 2.)
                .w(CARD_MAX_WIDTH)
                .flex();
            let offset = HIT_WIDTH + px(4.);
            let card = match self.side {
                RailSide::Left => card.left(offset),
                RailSide::Right => card.right(offset).justify_end(),
            };
            Some(
                card.child(
                    div()
                        .min_w(px(0.))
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
                ),
            )
        });

        let jump = Jump {
            handle: self.handle.clone(),
            step,
            total: self.total,
            ticks: ticks.len(),
            per_line,
            line_height: self.line_height,
            top_padding: self.top_padding,
        };
        let (state, notify_id) = (self.state.clone(), self.notify_id);

        div()
            .id("rail")
            .absolute()
            .map(|rail| on_side(rail, self.side, px(0.)))
            .top(top)
            .w(HIT_WIDTH)
            .h(height)
            .cursor(gpui::CursorStyle::Arrow)
            .children(tick_divs)
            .children(card)
            .child(
                canvas(
                    |bounds: Bounds<Pixels>, _, _| bounds,
                    move |_, bounds: Bounds<Pixels>, window, _| {
                        listeners(window, &state, &jump, bounds, notify_id);
                    },
                )
                .absolute()
                .size_full(),
            )
            .into_any_element()
    }
}

/// The mouse handlers of the rail, whose bounds are `bounds`.
fn listeners(
    window: &mut Window,
    state: &RailState,
    jump: &Jump,
    bounds: Bounds<Pixels>,
    notify_id: EntityId,
) {
    // Press on the rail: jump, and start scrubbing.
    let (state_down, jump_down) = (state.clone(), jump.clone());
    window.on_mouse_event(
        move |event: &MouseDownEvent, phase: DispatchPhase, _: &mut Window, cx: &mut App| {
            if phase == DispatchPhase::Bubble
                && event.button == MouseButton::Left
                && bounds.contains(&event.position)
            {
                state_down.0.scrubbing.set(true);
                state_down.0.hover.set(Some(event.position.y));
                jump_down.to(event.position.y - bounds.origin.y, bounds.size.height);
                cx.stop_propagation();
                cx.notify(notify_id);
            }
        },
    );
    // Move: hover, and while scrubbing jump, even off the rail.
    let (state_move, jump_move) = (state.clone(), jump.clone());
    window.on_mouse_event(
        move |event: &MouseMoveEvent, phase: DispatchPhase, _: &mut Window, cx: &mut App| {
            if phase != DispatchPhase::Bubble {
                return;
            }
            let scrubbing = state_move.0.scrubbing.get();
            if scrubbing && event.dragging() {
                jump_move.to(event.position.y - bounds.origin.y, bounds.size.height);
            }
            let hover = (scrubbing || bounds.contains(&event.position)).then_some(event.position.y);
            if hover.is_some() || state_move.0.hover.get().is_some() {
                state_move.0.hover.set(hover);
                cx.notify(notify_id);
            }
        },
    );
    // Release: end the scrub.
    let state_up = state.clone();
    window.on_mouse_event(
        move |event: &MouseUpEvent, phase: DispatchPhase, _: &mut Window, cx: &mut App| {
            if phase == DispatchPhase::Bubble
                && event.button == MouseButton::Left
                && state_up.0.scrubbing.take()
            {
                if !bounds.contains(&event.position) {
                    state_up.0.hover.set(None);
                }
                cx.notify(notify_id);
            }
        },
    );
}

/// The height of tick `i` from the top of a rail `height` high over `total`
/// rows, `step` rows to a tick.
fn tick_y(i: usize, step: usize, total: usize, height: Pixels) -> Pixels {
    height * ((i * step) as f32 / total.max(1) as f32)
}

/// The tick nearest to height `y`, among `ticks`. The ticks are evenly
/// spaced, so it is the one at the rounded share of them.
fn nearest_tick(y: Pixels, step: usize, total: usize, height: Pixels, ticks: usize) -> usize {
    let row = (y / height).clamp(0., 1.) * total as f32;
    ((row / step.max(1) as f32).round() as usize).min(ticks.saturating_sub(1))
}

/// The tick of the first row on screen.
fn current_tick(first_row: usize, step: usize, ticks: usize) -> usize {
    (first_row / step.max(1)).min(ticks.saturating_sub(1))
}

/// The first row on screen, when the content is scrolled by `offset` past
/// its top padding. A line counts once its top is on screen, as in the list.
fn first_row(offset: Pixels, line_height: Pixels, per_line: usize) -> usize {
    if line_height <= px(0.) {
        return 0;
    }
    ((offset / line_height).max(0.).floor() as usize) * per_line
}

/// How far to scroll to put the line of `row` at the top, no farther than
/// `max`. The first line starts after `top`.
fn line_offset(
    row: usize,
    per_line: usize,
    line_height: Pixels,
    top: Pixels,
    max: Pixels,
) -> Pixels {
    (top + line_height * (row / per_line.max(1)) as f32).min(max)
}

/// How much a tick grows, from 1 under the pointer to 0 at [`SPREAD`] ticks
/// from it, smoothly. `distance` is in ticks, either side.
fn magnification(distance: f32) -> f32 {
    let distance = distance.abs();
    if distance >= SPREAD {
        0.
    } else {
        (1. + (PI * distance / SPREAD).cos()) / 2.
    }
}

/// What the card shows for a tick.
fn tick_label(value: &SortValue) -> String {
    match value {
        SortValue::Text(text) => text.clone(),
        SortValue::Year(year) => year.to_string(),
        SortValue::Seconds(seconds) if *seconds >= 3_600 => {
            let seconds = u64::from(*seconds);
            format!("{}:{}", seconds / 3_600, format_seconds(seconds % 3_600))
        }
        SortValue::Seconds(seconds) => format_seconds(u64::from(*seconds)),
    }
}

#[cfg(test)]
mod tests;
