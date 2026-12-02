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
    MouseUpEvent, Pixels, Window, canvas, div, fill, point, px, size,
};
use tape_app::{ListingRail, RailSide, SortValue};

use crate::helpers::format_seconds;
use crate::root::scroll::{AnchoredScrollHandle, ScrollAnchor};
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
    /// The tick the scrub last jumped to: it jumps again only to another.
    last_scrub_tick: Cell<Option<usize>>,
}

/// What a rail remembers between frames. Keep one per rail on the root and
/// pass it to [`Rail`] each frame: every rail has its own, as each one's
/// mouse handlers act while its state says so.
#[derive(Clone, Default)]
pub(crate) struct RailState(Rc<RailCells>);

impl RailState {
    /// The rail is pressed, and the listing jumps along with the pointer.
    pub(crate) fn is_scrubbing(&self) -> bool {
        self.0.scrubbing.get()
    }
}

/// The rail of every listing, whose state lives on the root.
#[derive(Default)]
pub(crate) struct Rails {
    pub tracks: RailState,
    pub albums: RailState,
    pub artists: RailState,
}

/// The rail over the scrolling content of `scroll`: place it as a sibling of
/// the content inside a `.relative()` container exactly as large as the
/// content, with at least [`HIT_WIDTH`] of room on the rail's side.
pub(crate) struct Rail<'a> {
    pub side: RailSide,
    /// The anchored scroll state of the listing.
    pub scroll: &'a AnchoredScrollHandle,
    pub state: &'a RailState,
    /// What to notify when the rail changes: the catalog's surface.
    pub notify_id: EntityId,
    pub rail: &'a ListingRail,
    /// The rows of the listing.
    pub total: usize,
}

/// Where a jump of the rail goes: what the mouse handlers need.
#[derive(Clone)]
struct Jump {
    scroll: AnchoredScrollHandle,
    step: usize,
    total: usize,
    ticks: usize,
}

impl Jump {
    /// Put the row of the tick nearest to `y` (from the rail's top, on a
    /// rail `height` high) at the top, unless the scrub of `state` is there.
    fn to(&self, y: Pixels, height: Pixels, state: &RailState) {
        let tick = nearest_tick(y, self.step, self.total, height, self.ticks);
        if state.0.last_scrub_tick.replace(Some(tick)) == Some(tick) {
            return;
        }
        let anchor = if tick == 0 {
            ScrollAnchor::Top(px(0.))
        } else {
            ScrollAnchor::Item {
                index: tick * self.step,
                line_fraction: 0.,
            }
        };
        self.scroll.jump_to(anchor);
    }
}

impl Rail<'_> {
    pub(crate) fn render(self) -> AnyElement {
        let t = theme();
        let handle = self.scroll.base_handle();
        let area = handle.bounds();
        let max_offset = handle.max_offset().y;
        let ticks = &self.rail.ticks;
        // Nothing to scroll: no rail.
        if max_offset <= px(0.) || area.size.height <= px(0.) || ticks.is_empty() || self.total == 0
        {
            self.state.0.hover.set(None);
            self.state.0.scrubbing.set(false);
            self.state.0.last_scrub_tick.set(None);
            return div().into_any_element();
        }
        let step = self.rail.step.max(1);
        let height = area.size.height * HEIGHT_SHARE;
        let top = (area.size.height - height) / 2.;

        let first = self.scroll.first_visible();
        let current = current_tick(first, step, ticks.len());
        // The pointer's height from the rail's top.
        let pointer = self.state.0.hover.get().map(|y| y - area.origin.y - top);
        let spacing = height * (step as f32 / self.total as f32);

        // The ticks are painted, not laid out: up to 64 quads.
        let (side, total, count) = (self.side, self.total, ticks.len());
        let (current_color, color) = (t.text_secondary, t.scrollbar_thumb_active);
        let paint_ticks = move |bounds: Bounds<Pixels>, window: &mut Window| {
            for i in 0..count {
                let y = tick_y(i, step, total, height);
                let base = if i == current {
                    CURRENT_TICK_WIDTH
                } else {
                    TICK_WIDTH
                };
                let growth = pointer.map_or(0., |pointer| magnification((y - pointer) / spacing));
                let width = base + MAX_GROWTH * growth;
                let x = match side {
                    RailSide::Left => bounds.left() + px(2.),
                    RailSide::Right => bounds.right() - px(2.) - width,
                };
                let tick = Bounds::new(
                    point(x, bounds.top() + y - TICK_HEIGHT / 2.),
                    size(width, TICK_HEIGHT),
                );
                window.paint_quad(fill(tick, if i == current { current_color } else { color }));
            }
        };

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
            scroll: self.scroll.clone(),
            step,
            total: self.total,
            ticks: ticks.len(),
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
            .child(
                canvas(
                    |bounds: Bounds<Pixels>, _, _| bounds,
                    move |_, bounds: Bounds<Pixels>, window, _| {
                        paint_ticks(bounds, window);
                        listeners(window, &state, &jump, bounds, notify_id);
                    },
                )
                .absolute()
                .size_full(),
            )
            .children(card)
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
                state_down.0.last_scrub_tick.set(None);
                jump_down.to(
                    event.position.y - bounds.origin.y,
                    bounds.size.height,
                    &state_down,
                );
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
                jump_move.to(
                    event.position.y - bounds.origin.y,
                    bounds.size.height,
                    &state_move,
                );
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
                state_up.0.last_scrub_tick.set(None);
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
