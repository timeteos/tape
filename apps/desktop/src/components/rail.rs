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
    AnyElement, App, AvailableSpace, Bounds, DispatchPhase, EntityId, Hitbox, HitboxBehavior,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, Size, Window, canvas,
    div, fill, point, px, size,
};
use tape_app::{ListingRail, RailSide, SortValue};

use crate::helpers::{format_bytes, format_seconds};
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
/// The rail only appears when the listing is at least this many viewports tall,
/// so short lists do not show a sparse rail.
const MIN_VIEWPORTS: f32 = 3.;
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
    pub(crate) fn is_scrubbing(&self) -> bool {
        self.0.scrubbing.get()
    }

    pub(crate) fn clear(&self) {
        self.0.hover.set(None);
        self.0.scrubbing.set(false);
        self.0.last_scrub_tick.set(None);
    }
}

/// The rail of every listing, whose state lives on the root.
#[derive(Default)]
pub(crate) struct Rails {
    pub tracks: RailState,
    pub albums: RailState,
    pub artists: RailState,
}

impl Rails {
    pub(crate) fn reset(&self) {
        self.tracks.clear();
        self.albums.clear();
        self.artists.clear();
    }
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

struct RailFrame {
    rail_bounds: Bounds<Pixels>,
    hitbox: Hitbox,
    current: usize,
    pointer: Option<Pixels>,
    spacing: Pixels,
}

impl Rail<'_> {
    pub(crate) fn render(self) -> AnyElement {
        let t = theme();
        let ticks = &self.rail.ticks;
        if ticks.is_empty() || self.total == 0 {
            self.state.clear();
            return div().into_any_element();
        }
        let step = self.rail.step.max(1);
        let side = self.side;
        let total = self.total;
        let count = ticks.len();
        let tick_values = ticks.clone();
        let scroll = self.scroll.clone();
        let state = self.state.clone();
        let notify_id = self.notify_id;
        let jump = Jump {
            scroll: scroll.clone(),
            step,
            total,
            ticks: count,
        };
        let prepaint_state = state.clone();
        let (current_color, color) = (t.text_secondary, t.scrollbar_thumb_active);

        div()
            .id("rail")
            .absolute()
            .top_0()
            .bottom_0()
            .map(|rail| on_side(rail, side, px(0.)))
            .w(HIT_WIDTH)
            .child(
                canvas(
                    move |bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App| {
                        // Read scroll geometry after the sibling list/grid has run prepaint
                        // in this frame so the rail appears on the very first visit and
                        // follows resizes immediately.
                        let handle = scroll.base_handle();
                        let area = handle.bounds();
                        let max_offset = handle.max_offset().y;
                        if !enough_content(max_offset, area.size.height) {
                            prepaint_state.clear();
                            return None;
                        }
                        let height = area.size.height * HEIGHT_SHARE;
                        let top = (area.size.height - height) / 2.;
                        let rail_bounds = Bounds::new(
                            point(bounds.left(), area.origin.y + top),
                            size(HIT_WIDTH, height),
                        );
                        let hit = hit_bounds(rail_bounds);
                        let hitbox = window.insert_hitbox(hit, HitboxBehavior::Normal);
                        let first = scroll.first_visible();
                        let current = current_tick(first, step, count);
                        let hover = reconcile_hover(
                            prepaint_state.0.scrubbing.get(),
                            prepaint_state.0.hover.get(),
                            window.mouse_position(),
                            hit,
                        );
                        prepaint_state.0.hover.set(hover);
                        let pointer = hover.map(|y| y - rail_bounds.top());
                        let spacing = height * (step as f32 / total as f32);

                        if let Some(pointer_y) = pointer {
                            let tick = nearest_tick(pointer_y, step, total, height, count);
                            if let Some(value) = tick_values[tick].as_ref() {
                                let label = tick_label(value);
                                let y = tick_y(tick, step, total, height);
                                let card_row = div().w(CARD_MAX_WIDTH).flex();
                                let card_row = match side {
                                    RailSide::Left => card_row,
                                    RailSide::Right => card_row.justify_end(),
                                };
                                let mut card = card_row
                                    .child(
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
                                    )
                                    .into_any_element();
                                card.layout_as_root(
                                    Size::new(
                                        AvailableSpace::Definite(CARD_MAX_WIDTH),
                                        AvailableSpace::MaxContent,
                                    ),
                                    window,
                                    cx,
                                );
                                let offset = HIT_WIDTH + px(4.);
                                let card_x = match side {
                                    RailSide::Left => rail_bounds.left() + offset,
                                    RailSide::Right => {
                                        rail_bounds.right() - offset - CARD_MAX_WIDTH
                                    }
                                };
                                let card_origin =
                                    point(card_x, rail_bounds.top() + y - CARD_HEIGHT / 2.);
                                window.defer_draw(card, card_origin, 0, None);
                            }
                        }

                        Some(RailFrame {
                            rail_bounds,
                            hitbox,
                            current,
                            pointer,
                            spacing,
                        })
                    },
                    move |_, frame: Option<RailFrame>, window, _| {
                        let Some(frame) = frame else {
                            return;
                        };
                        window.set_cursor_style(gpui::CursorStyle::Arrow, &frame.hitbox);
                        let height = frame.rail_bounds.size.height;
                        window.paint_layer(|window| {
                            for i in 0..count {
                                let y = tick_y(i, step, total, height);
                                let base = if i == frame.current {
                                    CURRENT_TICK_WIDTH
                                } else {
                                    TICK_WIDTH
                                };
                                let growth = frame.pointer.map_or(0., |pointer| {
                                    magnification((y - pointer) / frame.spacing)
                                });
                                let width = base + MAX_GROWTH * growth;
                                let x = match side {
                                    RailSide::Left => frame.rail_bounds.left() + px(2.),
                                    RailSide::Right => frame.rail_bounds.right() - px(2.) - width,
                                };
                                let tick = Bounds::new(
                                    point(x, frame.rail_bounds.top() + y - TICK_HEIGHT / 2.),
                                    size(width, TICK_HEIGHT),
                                );
                                window.paint_quad(fill(
                                    tick,
                                    if i == frame.current {
                                        current_color
                                    } else {
                                        color
                                    },
                                ));
                            }
                        });
                        listeners(
                            window,
                            &state,
                            &jump,
                            frame.rail_bounds,
                            frame.hitbox,
                            notify_id,
                        );
                    },
                )
                .absolute()
                .size_full(),
            )
            .into_any_element()
    }
}

/// Extra vertical hit margin above the first tick and below the last tick so
/// clicking directly on the top or bottom tick always registers.
const HIT_PAD_Y: Pixels = px(4.);

fn hit_bounds(rail_bounds: Bounds<Pixels>) -> Bounds<Pixels> {
    Bounds::new(
        point(rail_bounds.left(), rail_bounds.top() - HIT_PAD_Y),
        size(
            rail_bounds.size.width,
            rail_bounds.size.height + HIT_PAD_Y * 2.,
        ),
    )
}

/// Drop stale hover when the rail moves or resizes away from the pointer,
/// while keeping off-rail movement intact during an active scrub.
fn reconcile_hover(
    scrubbing: bool,
    hover: Option<Pixels>,
    mouse: Point<Pixels>,
    hit: Bounds<Pixels>,
) -> Option<Pixels> {
    if scrubbing {
        hover
    } else if hover.is_some() {
        hit.contains(&mouse).then_some(mouse.y)
    } else {
        None
    }
}

/// The mouse handlers of the rail, whose tick bounds are `bounds`.
fn listeners(
    window: &mut Window,
    state: &RailState,
    jump: &Jump,
    bounds: Bounds<Pixels>,
    hitbox: Hitbox,
    notify_id: EntityId,
) {
    // Press on the rail: jump, and start scrubbing.
    let (state_down, jump_down) = (state.clone(), jump.clone());
    let hitbox_down = hitbox.clone();
    window.on_mouse_event(
        move |event: &MouseDownEvent, phase: DispatchPhase, window: &mut Window, cx: &mut App| {
            if phase == DispatchPhase::Bubble
                && event.button == MouseButton::Left
                && hitbox_down.is_hovered(window)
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
    let hitbox_move = hitbox.clone();
    window.on_mouse_event(
        move |event: &MouseMoveEvent, phase: DispatchPhase, window: &mut Window, cx: &mut App| {
            if phase != DispatchPhase::Bubble {
                return;
            }
            let mut scrubbing = state_move.0.scrubbing.get();
            if scrubbing {
                if event.dragging() {
                    jump_move.to(
                        event.position.y - bounds.origin.y,
                        bounds.size.height,
                        &state_move,
                    );
                } else {
                    // Button released outside the window without a MouseUpEvent.
                    state_move.0.scrubbing.set(false);
                    state_move.0.last_scrub_tick.set(None);
                    scrubbing = false;
                }
            }
            let hover = (scrubbing || hitbox_move.is_hovered(window)).then_some(event.position.y);
            if hover.is_some() || state_move.0.hover.get().is_some() {
                state_move.0.hover.set(hover);
                cx.notify(notify_id);
            }
        },
    );
    // Release: end the scrub.
    let state_up = state.clone();
    window.on_mouse_event(
        move |event: &MouseUpEvent, phase: DispatchPhase, window: &mut Window, cx: &mut App| {
            if phase == DispatchPhase::Bubble
                && event.button == MouseButton::Left
                && state_up.0.scrubbing.take()
            {
                state_up.0.last_scrub_tick.set(None);
                if !hitbox.is_hovered(window) {
                    state_up.0.hover.set(None);
                }
                cx.notify(notify_id);
            }
        },
    );
}

/// Whether the listing is tall enough relative to its viewport to show a rail.
fn enough_content(max_offset: Pixels, viewport_height: Pixels) -> bool {
    viewport_height > px(0.) && max_offset >= viewport_height * (MIN_VIEWPORTS - 1.)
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
        SortValue::Count(count) => count.to_string(),
        SortValue::Bytes(bytes) => format_bytes(*bytes),
    }
}

#[cfg(test)]
mod tests;
