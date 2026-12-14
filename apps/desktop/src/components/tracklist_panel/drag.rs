//! Pointer-tracked drag-and-drop state, in-place swap animations, and edge
//! auto-scroll for the desktop tracklist panel.

use std::time::{Duration, Instant};

use gpui::prelude::*;
use gpui::{Context, MouseMoveEvent, Pixels, Point, Rgba, Task, div, point, px};
use tape_app::{AppCommand, PlaybackCommand, TrackRowViewModel, TracklistVersion};

use super::{Layout, REMOVE_BUTTON_WIDTH, ROW_GAP, ROW_HEIGHT, ROW_PAD_X, item_at};
use crate::root::{Surface, TapeRoot};
use crate::theme::theme;

const DRAG_THRESHOLD: f32 = 4.;
const SCROLL_EDGE: f32 = 44.;
const SCROLL_SPEED: f32 = 420.;
const SWAP_ANIM_DURATION: Duration = Duration::from_millis(160);
const SETTLE_DURATION: Duration = Duration::from_millis(160);
const SWAP_WAIT: Duration = Duration::from_millis(3000);

fn ease_out_cubic(t: f32) -> f32 {
    let inv = 1. - t.clamp(0., 1.);
    1. - inv * inv * inv
}

#[derive(Clone, Copy)]
pub(super) struct TracklistViewport {
    pub(super) top: Pixels,
    pub(super) height: f32,
    pub(super) offset_y: f32,
    pub(super) max_offset_y: f32,
}

enum Phase {
    Pending {
        version: TracklistVersion,
        position: usize,
        index: usize,
        entry: TrackRowViewModel,
        start_mouse: Point<Pixels>,
        grab_offset_y: f32,
    },
    Active {
        version: TracklistVersion,
        from: usize,
        to: usize,
        entry: TrackRowViewModel,
        grab_offset_y: f32,
        pointer_y: f32,
    },
    Settling {
        version: TracklistVersion,
        from: usize,
        to: usize,
        entry: TrackRowViewModel,
        start_top: f32,
        started_at: Instant,
        swapped: bool,
        confirmed: bool,
    },
}

struct DisplacedRow {
    source_pos: usize,
    target_slot: usize,
    from_y: f32,
    to_y: f32,
    started_at: Instant,
}

#[derive(Clone, Copy)]
pub(super) struct Swap {
    pub(super) from: usize,
    pub(super) to: usize,
}

impl Swap {
    pub(super) fn shown_position(self, position: usize) -> usize {
        if position == self.to {
            self.from
        } else if position == self.from {
            self.to
        } else {
            position
        }
    }
}

/// Pointer-tracked drag-and-drop state for the tracklist panel.
#[derive(Default)]
pub(crate) struct TracklistDragState {
    phase: Option<Phase>,
    displaced: Vec<DisplacedRow>,
    last_autoscroll: Option<Instant>,
    confirm_timeout: Option<Task<()>>,
}

impl TracklistDragState {
    pub(crate) fn clear(&mut self) {
        *self = Self::default();
    }

    pub(super) fn is_active(&self) -> bool {
        matches!(self.phase, Some(Phase::Active { .. }))
    }

    pub(super) fn is_dragging(&self) -> bool {
        matches!(self.phase, Some(Phase::Active { .. } | Phase::Settling { .. }))
    }

    pub(crate) fn on_version_changed(&mut self, version: TracklistVersion, total_count: usize) {
        match &mut self.phase {
            Some(Phase::Pending { version: v, .. }) if *v != version => self.phase = None,
            Some(Phase::Active { version: v, .. }) if *v != version => self.clear(),
            Some(Phase::Settling {
                version: v,
                to,
                confirmed,
                ..
            }) => {
                if *to >= total_count {
                    self.clear();
                } else if *v != version {
                    *confirmed = true;
                    self.confirm_timeout = None;
                }
            }
            None => self.displaced.clear(),
            _ => {}
        }
    }

    pub(super) fn optimistic_swap(&self, view_version: TracklistVersion) -> Option<Swap> {
        match &self.phase {
            Some(Phase::Active { version, from, to, .. }) if *version == view_version => {
                Some(Swap { from: *from, to: *to })
            }
            Some(Phase::Settling {
                version,
                from,
                to,
                swapped: true,
                confirmed: false,
                ..
            }) if *version == view_version => Some(Swap { from: *from, to: *to }),
            _ => None,
        }
    }

    /// Slot owned by the lifted/landing card, rendered in place as the dashed gap.
    pub(super) fn hidden_slot(&self) -> Option<usize> {
        match &self.phase {
            Some(Phase::Active { to, .. } | Phase::Settling { to, .. }) => Some(*to),
            _ => None,
        }
    }

    /// Opacity for the in-place dashed gap box (1 while dragging, fading out while settling).
    pub(super) fn gap_opacity(&self, now: Instant, reduce_motion: bool) -> f32 {
        match &self.phase {
            Some(Phase::Active { .. }) => 1.,
            Some(Phase::Settling { started_at, .. }) if !reduce_motion => {
                let t = now.saturating_duration_since(*started_at).as_secs_f32()
                    / SETTLE_DURATION.as_secs_f32();
                1. - ease_out_cubic(t)
            }
            _ => 0.,
        }
    }

    /// Vertical in-place slide offset (px) for a displaced row at `slot`.
    pub(super) fn displaced_offset_y(&self, slot: usize, now: Instant) -> f32 {
        let Some(row) = self.displaced.iter().find(|r| r.target_slot == slot) else {
            return 0.;
        };
        let t = ease_out_cubic(
            now.saturating_duration_since(row.started_at).as_secs_f32()
                / SWAP_ANIM_DURATION.as_secs_f32(),
        );
        (row.from_y - row.to_y) * (1. - t)
    }

    fn push_displaced(
        &mut self,
        source_pos: usize,
        target_slot: usize,
        mut from_y: f32,
        to_y: f32,
        now: Instant,
        reduce_motion: bool,
    ) {
        if reduce_motion || (from_y - to_y).abs() < 0.5 {
            self.displaced.retain(|r| r.target_slot != target_slot);
            return;
        }
        if let Some(pos) = self.displaced.iter().position(|r| r.source_pos == source_pos) {
            let prev = self.displaced.remove(pos);
            let t = ease_out_cubic(
                now.saturating_duration_since(prev.started_at).as_secs_f32()
                    / SWAP_ANIM_DURATION.as_secs_f32(),
            );
            from_y = prev.from_y + (prev.to_y - prev.from_y) * t;
        }
        self.displaced.retain(|r| r.target_slot != target_slot);
        self.displaced.push(DisplacedRow {
            source_pos,
            target_slot,
            from_y,
            to_y,
            started_at: now,
        });
    }

    pub(super) fn prune(&mut self, now: Instant, reduce_motion: bool) {
        self.displaced.retain(|r| {
            !reduce_motion && now.saturating_duration_since(r.started_at) < SWAP_ANIM_DURATION
        });
        if let Some(Phase::Settling {
            started_at,
            swapped,
            confirmed,
            ..
        }) = &self.phase
        {
            let elapsed = now.saturating_duration_since(*started_at);
            if (reduce_motion || elapsed >= SETTLE_DURATION)
                && (!swapped || *confirmed || elapsed >= SWAP_WAIT)
            {
                self.phase = None;
                self.confirm_timeout = None;
            }
        }
    }

    pub(super) fn needs_animation_frame(
        &self,
        now: Instant,
        viewport: TracklistViewport,
        reduce_motion: bool,
    ) -> bool {
        if !self.displaced.is_empty() {
            return true;
        }
        match &self.phase {
            Some(Phase::Settling { started_at, .. }) => {
                !reduce_motion && now.saturating_duration_since(*started_at) < SETTLE_DURATION
            }
            Some(Phase::Active { pointer_y, .. }) => {
                let speed = autoscroll_speed(*pointer_y, viewport.height);
                (speed < 0. && viewport.offset_y < -0.5)
                    || (speed > 0.
                        && viewport.max_offset_y > 0.
                        && viewport.offset_y > -viewport.max_offset_y + 0.5)
            }
            _ => false,
        }
    }
}

pub(super) fn autoscroll_speed(pointer_y: f32, viewport_height: f32) -> f32 {
    if viewport_height <= SCROLL_EDGE * 2. {
        return 0.;
    }
    if pointer_y < SCROLL_EDGE {
        -SCROLL_SPEED * ((SCROLL_EDGE - pointer_y) / SCROLL_EDGE).clamp(0., 1.)
    } else if pointer_y > viewport_height - SCROLL_EDGE {
        SCROLL_SPEED * ((pointer_y - (viewport_height - SCROLL_EDGE)) / SCROLL_EDGE).clamp(0., 1.)
    } else {
        0.
    }
}

fn clamp_card_top(pointer_y: f32, grab_offset_y: f32, viewport_height: f32) -> f32 {
    let raw = pointer_y - grab_offset_y;
    if viewport_height <= ROW_HEIGHT {
        return raw;
    }
    raw.clamp(-ROW_HEIGHT * 0.25, viewport_height - ROW_HEIGHT * 0.75)
}

impl TapeRoot {
    pub(super) fn tracklist_viewport(&self) -> TracklistViewport {
        let handle = &self.tracklist_scroll_handle.0.borrow().base_handle;
        let bounds = handle.bounds();
        TracklistViewport {
            top: bounds.top(),
            height: bounds.size.height.as_f32(),
            offset_y: handle.offset().y.as_f32(),
            max_offset_y: handle.max_offset().y.as_f32(),
        }
    }

    pub(super) fn press_tracklist_row(
        &mut self,
        version: TracklistVersion,
        index: usize,
        position: usize,
        mouse_position: Point<Pixels>,
    ) {
        let busy = matches!(
            self.tracklist_drag.phase,
            Some(
                Phase::Active { .. }
                    | Phase::Settling {
                        swapped: true,
                        confirmed: false,
                        ..
                    }
            )
        );
        if busy || version != self.tracklist_view.version {
            return;
        }
        let Some(entry) = self.tracklist_entry_at(position).cloned() else {
            return;
        };
        let viewport = self.tracklist_viewport();
        let row_top = index as f32 * ROW_HEIGHT + viewport.offset_y;
        let pointer_y = (mouse_position.y - viewport.top).as_f32();
        self.tracklist_drag.phase = Some(Phase::Pending {
            version,
            position,
            index,
            entry,
            start_mouse: mouse_position,
            grab_offset_y: (pointer_y - row_top).clamp(0., ROW_HEIGHT),
        });
    }

    fn retarget_tracklist_drag(&mut self, reduce_motion: bool) {
        let layout = Layout::from_view(&self.tracklist_view);
        let head = self.tracklist_view.head;
        let viewport = self.tracklist_viewport();
        let Some(Phase::Active {
            from,
            to,
            grab_offset_y,
            pointer_y,
            ..
        }) = &mut self.tracklist_drag.phase
        else {
            return;
        };
        let card_top = clamp_card_top(*pointer_y, *grab_offset_y, viewport.height);
        let Some(candidate) = layout.position_at_y(card_top + ROW_HEIGHT * 0.5 - viewport.offset_y)
        else {
            return;
        };
        let (from, old_to) = (*from, *to);
        let new_to = layout.drop_target(head, from, candidate);
        if new_to == old_to {
            return;
        }
        *to = new_to;

        let now = Instant::now();
        if old_to != from
            && let (Some(from_y), Some(to_y)) = (layout.content_y_of(from), layout.content_y_of(old_to))
        {
            self.tracklist_drag
                .push_displaced(old_to, old_to, from_y, to_y, now, reduce_motion);
        }
        if new_to != from
            && let (Some(from_y), Some(to_y)) = (layout.content_y_of(new_to), layout.content_y_of(from))
        {
            self.tracklist_drag
                .push_displaced(new_to, from, from_y, to_y, now, reduce_motion);
        }
    }

    pub(crate) fn handle_tracklist_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        if !matches!(
            self.tracklist_drag.phase,
            Some(Phase::Pending { .. } | Phase::Active { .. })
        ) {
            return false;
        }
        if !event.dragging() {
            return self.finish_tracklist_drag(event.position, cx);
        }

        let viewport = self.tracklist_viewport();
        if let Some(Phase::Pending { start_mouse, .. }) = &self.tracklist_drag.phase {
            let dx = (event.position.x - start_mouse.x).as_f32();
            let dy = (event.position.y - start_mouse.y).as_f32();
            if dx.hypot(dy) < DRAG_THRESHOLD {
                return true;
            }
            let Some(Phase::Pending {
                version,
                position,
                entry,
                grab_offset_y,
                ..
            }) = self.tracklist_drag.phase.take()
            else {
                return false;
            };
            self.tracklist_drag.confirm_timeout = None;
            self.tracklist_drag.last_autoscroll = None;
            self.tracklist_drag.phase = Some(Phase::Active {
                version,
                from: position,
                to: position,
                entry,
                grab_offset_y,
                pointer_y: (event.position.y - viewport.top).as_f32(),
            });
            self.retarget_tracklist_drag(cx.reduce_motion());
            self.surfaces.notify(Surface::Tracklist, cx);
            return true;
        }

        if let Some(Phase::Active { pointer_y, .. }) = &mut self.tracklist_drag.phase {
            *pointer_y = (event.position.y - viewport.top).as_f32();
            self.retarget_tracklist_drag(cx.reduce_motion());
            self.surfaces.notify(Surface::Tracklist, cx);
            return true;
        }

        false
    }

    pub(crate) fn finish_tracklist_drag(
        &mut self,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) -> bool {
        match self.tracklist_drag.phase.take() {
            Some(Phase::Pending {
                version,
                position: pos,
                index,
                ..
            }) => {
                let base_handle = self.tracklist_scroll_handle.0.borrow().base_handle.clone();
                if item_at(&base_handle, position) == Some(index) {
                    self.dispatch(AppCommand::Playback(
                        PlaybackCommand::ActivateTracklistEntry {
                            version,
                            position: pos,
                            play: true,
                        },
                    ));
                    cx.notify();
                }
                true
            }
            Some(Phase::Active {
                version,
                from,
                to,
                entry,
                grab_offset_y,
                pointer_y,
            }) => {
                self.tracklist_drag.last_autoscroll = None;
                let viewport = self.tracklist_viewport();
                let start_top = clamp_card_top(pointer_y, grab_offset_y, viewport.height);
                let swapped = to != from && version == self.tracklist_view.version;
                if swapped {
                    self.dispatch(AppCommand::Playback(
                        PlaybackCommand::SwapTracklistEntries {
                            version,
                            first: from,
                            second: to,
                        },
                    ));
                }
                self.tracklist_drag.phase = Some(Phase::Settling {
                    version,
                    from,
                    to,
                    entry,
                    start_top,
                    started_at: Instant::now(),
                    swapped,
                    confirmed: false,
                });
                self.tracklist_drag.confirm_timeout = swapped.then(|| {
                    cx.spawn(async move |this, cx| {
                        cx.background_executor().timer(SWAP_WAIT).await;
                        let _ = this.update(cx, |this, cx| {
                            this.tracklist_drag.prune(Instant::now(), cx.reduce_motion());
                            this.surfaces.notify(Surface::Tracklist, cx);
                        });
                    })
                });
                self.surfaces.notify(Surface::Tracklist, cx);
                true
            }
            other => {
                self.tracklist_drag.phase = other;
                false
            }
        }
    }

    pub(crate) fn cancel_tracklist_drag(&mut self, cx: &mut Context<Self>) -> bool {
        if !matches!(
            self.tracklist_drag.phase,
            Some(Phase::Pending { .. } | Phase::Active { .. })
        ) {
            return false;
        }
        self.tracklist_drag.clear();
        self.surfaces.notify(Surface::Tracklist, cx);
        true
    }

    pub(super) fn step_tracklist_autoscroll(&mut self, now: Instant, reduce_motion: bool) {
        let Some(Phase::Active { pointer_y, .. }) = &self.tracklist_drag.phase else {
            self.tracklist_drag.last_autoscroll = None;
            return;
        };
        let viewport = self.tracklist_viewport();
        let speed = autoscroll_speed(*pointer_y, viewport.height);
        if speed == 0. {
            self.tracklist_drag.last_autoscroll = None;
            return;
        }
        let dt = self
            .tracklist_drag
            .last_autoscroll
            .map_or(0.016, |last| now.saturating_duration_since(last).as_secs_f32())
            .min(0.05);
        self.tracklist_drag.last_autoscroll = Some(now);

        if viewport.max_offset_y <= 0. {
            return;
        }
        let next = (viewport.offset_y - speed * dt).clamp(-viewport.max_offset_y, 0.);
        if (next - viewport.offset_y).abs() > 0.01 {
            self.tracklist_scroll_handle
                .0
                .borrow()
                .base_handle
                .set_offset(point(px(0.), px(next)));
            self.retarget_tracklist_drag(reduce_motion);
        }
    }

    pub(super) fn render_gap_slot(opacity: f32) -> gpui::AnyElement {
        let t = theme();
        let tint = Rgba {
            a: t.accent.a * 0.10,
            ..t.accent
        };
        div()
            .w_full()
            .h(px(ROW_HEIGHT))
            .px(px(ROW_PAD_X))
            .py(px(4.))
            .when(opacity > 0.01, |this| {
                this.child(
                    div()
                        .size_full()
                        .rounded_md()
                        .border_1()
                        .border_dashed()
                        .border_color(t.accent)
                        .bg(tint)
                        .opacity(opacity),
                )
            })
            .into_any_element()
    }

    pub(super) fn render_held_row(
        &self,
        layout: Layout,
        viewport: TracklistViewport,
        now: Instant,
        reduce_motion: bool,
    ) -> Option<gpui::AnyElement> {
        let (entry, from, top, lift) = match &self.tracklist_drag.phase {
            Some(Phase::Active {
                from,
                entry,
                grab_offset_y,
                pointer_y,
                ..
            }) => (
                entry,
                *from,
                clamp_card_top(*pointer_y, *grab_offset_y, viewport.height),
                1.,
            ),
            Some(Phase::Settling {
                from,
                to,
                entry,
                start_top,
                started_at,
                ..
            }) => {
                let target_top = layout.content_y_of(*to)? + viewport.offset_y;
                let progress = if reduce_motion {
                    1.
                } else {
                    ease_out_cubic(
                        now.saturating_duration_since(*started_at).as_secs_f32()
                            / SETTLE_DURATION.as_secs_f32(),
                    )
                };
                (
                    entry,
                    *from,
                    *start_top + (target_top - *start_top) * progress,
                    1. - progress,
                )
            }
            _ => return None,
        };

        let t = theme();
        let is_history = self.tracklist_view.head.is_some_and(|h| from < h);
        let inset = 4. * lift;
        let border = Rgba {
            a: t.border_modal.a * lift,
            ..t.border_modal
        };
        let mut card = Self::row_content_frame(entry, is_history, false, false, true, None)
            .absolute()
            .left(px(inset))
            .right(px(inset))
            .top(px(top))
            .rounded_md()
            .bg(if lift > 0.05 { t.bg_muted } else { t.bg_panel })
            .border_1()
            .border_color(border)
            .child(div().flex_none().w(px(ROW_GAP + REMOVE_BUTTON_WIDTH)));
        if lift > 0.15 {
            card = card.shadow_md();
        }
        Some(card.into_any_element())
    }
}
