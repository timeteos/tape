use std::ops::Range;
use std::time::Instant;

use gpui::prelude::*;
use gpui::{
    App, Context, CursorStyle, DispatchPhase, Div, MouseButton, MouseDownEvent, MouseMoveEvent,
    ObjectFit, Pixels, Point, Rgba, ScrollHandle, Window, canvas, div, px, rems,
};
use tape_app::{AppCommand, PlaybackCommand, TrackRowViewModel};

mod drag;

pub(crate) use drag::TracklistDragState;

use crate::components::now_playing::NowPlaying;
use crate::components::scrollbar::Scrollbar;
use crate::components::ui::{
    Key, StripForm, WindowCorners, artwork, ghost_icon_button, h_flex, key_strip, mono, v_flex,
};
use crate::components::uniform_list::uniform_list;
use crate::icons::Icon;
use crate::root::{Surface, TapeRoot};
use crate::theme::theme;

/// Height of a tracklist row; the list is virtualized with a fixed height.
const ROW_HEIGHT: f32 = 48.;
const ROW_PAD_X: f32 = 8.;
const GRIP_WIDTH: f32 = 12.;
const GRIP_GAP: f32 = 6.;
const ARTWORK_SIZE: f32 = 36.;
const ROW_GAP: f32 = 10.;
/// Width of the hover remove button (`ghost_icon_button`), whose room a
/// non-current row keeps without it.
const REMOVE_BUTTON_WIDTH: f32 = 22.;
/// Left inset of the separator under a row: past the grip and artwork.
const SEPARATOR_INSET: f32 = ROW_PAD_X + GRIP_WIDTH + GRIP_GAP + ARTWORK_SIZE + ROW_GAP;
/// Half-window fetched around the head when following it (matches `crates/app`).
const FOLLOW_RADIUS: usize = 50;
/// Explicit page window returned by `crates/app` (`TRACKLIST_ROWS * 2`).
const PAGE_WINDOW: usize = FOLLOW_RADIUS * 2;
/// Buffer requested before the first visible row when scrolling away from the head.
const SCROLL_LEAD: usize = 25;

/// Virtual layout of the unified tracklist (O(1) lookup, no materialization).
#[derive(Clone, Copy)]
struct Layout {
    total: usize,
    queue_start: usize,
    queue_len: usize,
    has_queue: bool,
    has_next_header: bool,
}

impl Layout {
    fn from_view(view: &tape_app::TracklistViewModel) -> Self {
        let total = view.total_count;
        let queue_start = view.head.map_or(0, |head| head + 1).min(total);
        let queue_len = view.queue_len.min(total.saturating_sub(queue_start));
        let next_start = queue_start + queue_len;
        let has_queue = queue_len > 0;
        let has_next_header = has_queue && next_start < total;
        Self {
            total,
            queue_start,
            queue_len,
            has_queue,
            has_next_header,
        }
    }

    fn item_count(self) -> usize {
        self.total + usize::from(self.has_queue) + usize::from(self.has_next_header)
    }

    fn item_at(self, index: usize) -> Option<TracklistItem> {
        if index >= self.item_count() {
            return None;
        }
        if !self.has_queue || index < self.queue_start {
            return Some(TracklistItem::Row(index));
        }
        if index == self.queue_start {
            return Some(TracklistItem::QueueHeader);
        }
        let next_header_at = self.queue_start + 1 + self.queue_len;
        if index < next_header_at {
            return Some(TracklistItem::Row(index - 1));
        }
        if self.has_next_header && index == next_header_at {
            return Some(TracklistItem::NextHeader);
        }
        let offset = 1 + usize::from(self.has_next_header);
        Some(TracklistItem::Row(index - offset))
    }

    /// Virtual list index for a tape position (inverse of `item_at`).
    fn index_of(self, position: usize) -> Option<usize> {
        if position >= self.total {
            return None;
        }
        if !self.has_queue || position < self.queue_start {
            return Some(position);
        }
        if position < self.queue_start + self.queue_len {
            return Some(position + 1);
        }
        let offset = 1 + usize::from(self.has_next_header);
        Some(position + offset)
    }

    /// Top Y (in list content coordinates) of a tape position.
    fn content_y_of(self, position: usize) -> Option<f32> {
        self.index_of(position).map(|idx| idx as f32 * ROW_HEIGHT)
    }

    /// Tape position at `content_y` px from the top of the list; on a header,
    /// the row immediately under it.
    fn position_at_y(self, content_y: f32) -> Option<usize> {
        if self.total == 0 {
            return None;
        }
        let raw_index = (content_y / ROW_HEIGHT).floor().max(0.) as usize;
        if raw_index >= self.item_count() {
            return Some(self.total - 1);
        }
        match self.item_at(raw_index) {
            Some(TracklistItem::Row(pos)) => Some(pos),
            Some(TracklistItem::QueueHeader) => Some(self.queue_start.min(self.total - 1)),
            Some(TracklistItem::NextHeader) => {
                Some((self.queue_start + self.queue_len).min(self.total - 1))
            }
            None => Some(self.total - 1),
        }
    }

    /// Where the row at `from` can be dropped: on its side of the current
    /// entry, which the core never swaps.
    fn drop_target(self, head: Option<usize>, from: usize, candidate: usize) -> usize {
        if self.total == 0 {
            return 0;
        }
        match head {
            Some(head) if from < head => candidate.min(head - 1),
            Some(head) => candidate.clamp((head + 1).min(self.total - 1), self.total - 1),
            None => candidate.min(self.total - 1),
        }
    }

    /// Map a visible range of virtual indices to the inclusive tape-position span they touch.
    fn tape_span(self, visible: Range<usize>) -> Option<(usize, usize)> {
        let mut first = None;
        let mut last = None;
        for index in visible.start..visible.end.min(self.item_count()) {
            if let Some(TracklistItem::Row(pos)) = self.item_at(index) {
                first.get_or_insert(pos);
                last = Some(pos);
            }
        }
        first.zip(last)
    }
}

/// An item of the tracklist's single virtualized list.
#[derive(Clone, Copy)]
enum TracklistItem {
    /// The tape row at this position.
    Row(usize),
    QueueHeader,
    NextHeader,
}

/// The item of the list under `position`, given its scroll handle.
fn item_at(handle: &ScrollHandle, position: Point<Pixels>) -> Option<usize> {
    let bounds = handle.bounds();
    bounds.contains(&position).then(|| {
        ((position.y - bounds.top() - handle.offset().y) / px(ROW_HEIGHT)).floor() as usize
    })
}

/// Two columns of three square dots, matching the mobile grip handle.
fn grip_dots(color: Rgba) -> Div {
    let dots = div()
        .w(px(6.))
        .flex()
        .flex_wrap()
        .gap(px(2.))
        .children((0..6).map(|_| div().w(px(2.)).h(px(2.)).bg(color)));
    h_flex()
        .flex_none()
        .w(px(GRIP_WIDTH))
        .h_full()
        .justify_center()
        .child(dots)
}

impl TapeRoot {
    fn tracklist_entry_at(&self, position: usize) -> Option<&TrackRowViewModel> {
        let loaded = &self.tracklist_view.visible_range;
        if position >= loaded.start && position < loaded.end {
            self.tracklist_view.rows.get(position - loaded.start)
        } else {
            None
        }
    }

    pub(crate) fn render_tracklist_panel(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let t = theme();
        let now = Instant::now();
        let reduce_motion = cx.reduce_motion();
        // Advance frame-driven drag auto-scroll and prune completed transitions
        // here (driven by `window.request_animation_frame()`, like `content.rs`),
        // using the scroll handle bounds measured on the previous frame.
        self.step_tracklist_autoscroll(now, reduce_motion);
        self.tracklist_drag.prune(now, reduce_motion);

        let total = self.tracklist_view.total_count;
        let count_label = if total == 1 {
            "1 track".to_owned()
        } else {
            format!("{total} tracks")
        };

        let header = h_flex()
            .w_full()
            .h(px(32.))
            .flex_none()
            .px(px(10.))
            .justify_between()
            .child(
                mono(h_flex().gap(px(8.)).text_size(rems(11. / 16.)))
                    .child(div().text_color(t.text_faint).child("TRACKLIST"))
                    .child(div().text_color(t.text_muted).child(count_label)),
            )
            .child(key_strip(
                StripForm::Bordered,
                [Key::new(
                    "clear-tracklist",
                    Some(Box::new(cx.listener(|this, _, _, cx| {
                        this.clear_tracklist();
                        cx.notify();
                    }))),
                )
                .label("Clear")],
            ));

        let layout = Layout::from_view(&self.tracklist_view);
        let item_count = layout.item_count();
        let is_active_drag = self.tracklist_drag.is_active();
        let is_dragging = self.tracklist_drag.is_dragging();

        let body = if item_count == 0 {
            h_flex()
                .flex_1()
                .p(px(12.))
                .justify_center()
                .text_sm()
                .text_color(t.text_muted)
                .child("The tracklist is empty.")
                .into_any_element()
        } else {
            let entity = cx.entity().clone();
            let range_entity = entity.clone();
            let notify_id = self.surfaces.id(Surface::Tracklist);
            let base_handle = self.tracklist_scroll_handle.0.borrow().base_handle.clone();
            let viewport = self.tracklist_viewport();
            if self
                .tracklist_drag
                .needs_animation_frame(now, viewport, reduce_motion)
            {
                window.request_animation_frame();
            }

            // The row under the pointer shows its remove button; none under a
            // modal or a menu, which take the pointer, or during a drag.
            let covered = !self.overlays.is_empty() || self.tracklist_view.replacement.is_some();
            let hovered_cell = std::rc::Rc::new(std::cell::Cell::new(None));
            let hovered_for_items = hovered_cell.clone();
            let handle_for_items = base_handle.clone();
            // Draw the tracklist again when the pointer moves to another row.
            let hover_handle = base_handle.clone();
            let hovered_for_move = hovered_cell.clone();
            let track_hover = move |_, _, window: &mut Window, _: &mut App| {
                let painted = hovered_for_move.get();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                    if phase == DispatchPhase::Bubble
                        && !cx.has_active_drag()
                        && item_at(&hover_handle, event.position) != painted
                    {
                        cx.notify(notify_id);
                    }
                });
            };

            let swap = self
                .tracklist_drag
                .optimistic_swap(self.tracklist_view.version);
            let hidden_slot = self.tracklist_drag.hidden_slot();
            let gap_opacity = self.tracklist_drag.gap_opacity(now, reduce_motion);
            let held_overlay = self.render_held_row(layout, viewport, now, reduce_motion);

            div()
                .flex_1()
                .relative()
                .overflow_hidden()
                .when(is_active_drag, |this| {
                    this.cursor(CursorStyle::ClosedHand)
                })
                .child(
                    uniform_list(
                        "tracklist-scroll",
                        item_count,
                        px(ROW_HEIGHT),
                        self.tracklist_scroll_handle.clone(),
                        move |index, _width, window, cx| {
                            let Some(item) = layout.item_at(index) else {
                                return div().into_any_element();
                            };
                            let hovered = (!covered && !is_dragging && !cx.has_active_drag())
                                .then(|| item_at(&handle_for_items, window.mouse_position()))
                                .flatten();
                            hovered_for_items.set(hovered);
                            entity.update(cx, |this, cx| match item {
                                TracklistItem::Row(position) => {
                                    let this = &*this;
                                    if hidden_slot == Some(position) {
                                        return Self::render_gap_slot(gap_opacity);
                                    }
                                    let source_pos = swap.map_or(position, |swap| {
                                        swap.shown_position(position)
                                    });
                                    let offset_y =
                                        this.tracklist_drag.displaced_offset_y(position, now);
                                    if let Some(row) = this.tracklist_entry_at(source_pos) {
                                        let hovered = hovered == Some(index);
                                        this.render_tracklist_row(
                                            index,
                                            position,
                                            row,
                                            hovered,
                                            offset_y,
                                            cx,
                                        )
                                    } else {
                                        Self::render_tracklist_placeholder(index)
                                    }
                                }
                                TracklistItem::QueueHeader => this.render_queue_header(cx),
                                TracklistItem::NextHeader => Self::render_section_header("Next up"),
                            })
                        },
                    )
                    .on_visible_range(move |visible, _window, cx| {
                        range_entity.update(cx, |this, _| {
                            this.ensure_tracklist_page(visible);
                        });
                    }),
                )
                .children(held_overlay)
                // Under a modal, a menu, or an active drag, hover is suppressed.
                .when(!covered && !is_dragging, |this| {
                    this.child(canvas(|_, _, _| {}, track_hover).absolute().size_full())
                })
                .child(
                    Scrollbar {
                        handle: &base_handle,
                        state: &self.tracklist_scrollbar,
                        notify_id,
                    }
                    .render(),
                )
                .into_any_element()
        };

        v_flex()
            .w(t.panel_width)
            .h_full()
            .flex_none()
            .flex_shrink_0()
            .bg(t.bg_panel)
            .map(|panel| WindowCorners::current().round_bottom(panel, false, true))
            .border_l_1()
            .border_color(t.border)
            .child(header)
            .child(Self::sidebar_divider())
            .child(body)
            .into_any_element()
    }

    fn ensure_tracklist_page(&mut self, visible: Range<usize>) {
        let layout = Layout::from_view(&self.tracklist_view);
        let Some((first, last)) = layout.tape_span(visible) else {
            return;
        };
        let loaded = &self.tracklist_view.visible_range;
        if first >= loaded.start && last < loaded.end {
            return;
        }
        let head = self.tracklist_view.head.unwrap_or(0);
        let span = last - first + 1;
        let target = if first >= head.saturating_sub(FOLLOW_RADIUS) && last <= head + FOLLOW_RADIUS
        {
            None
        } else {
            // Keep the lead small enough that the returned `PAGE_WINDOW` covers `last`.
            let lead = SCROLL_LEAD.min(PAGE_WINDOW.saturating_sub(span));
            Some(first.saturating_sub(lead))
        };
        if self.requested_tracklist_page == Some(target) {
            return;
        }
        self.requested_tracklist_page = Some(target);
        self.tracklist_follows_head = target.is_none();
        self.dispatch(AppCommand::Playback(PlaybackCommand::ReadTracklistPage {
            start: target,
        }));
    }

    fn render_tracklist_placeholder(index: usize) -> gpui::AnyElement {
        let t = theme();
        let title_width = 96. + ((index * 37) % 72) as f32;
        h_flex()
            .w_full()
            .h(px(ROW_HEIGHT))
            .flex_none()
            .px(px(ROW_PAD_X))
            .child(div().flex_none().w(px(GRIP_WIDTH + GRIP_GAP)))
            .child(
                div()
                    .flex_none()
                    .w(px(ARTWORK_SIZE))
                    .h(px(ARTWORK_SIZE))
                    .rounded_sm()
                    .bg(t.artwork_fallback_bg),
            )
            .child(
                v_flex()
                    .flex_1()
                    .pl(px(ROW_GAP))
                    .gap(px(6.))
                    .child(
                        div()
                            .w(px(title_width))
                            .h(px(10.))
                            .rounded_sm()
                            .bg(t.artwork_fallback_bg),
                    )
                    .child(
                        div()
                            .w(px(64.))
                            .h(px(8.))
                            .rounded_sm()
                            .bg(t.artwork_fallback_bg),
                    ),
            )
            .into_any_element()
    }

    /// A 48px section header, its label at the bottom.
    fn section_header_frame(
        label: &'static str,
        count: Option<usize>,
        trailing: Option<gpui::AnyElement>,
    ) -> Div {
        let t = theme();
        div()
            .w_full()
            .h(px(ROW_HEIGHT))
            .flex_none()
            .px(px(10.))
            .pb(px(6.))
            .flex()
            .items_end()
            .justify_between()
            .child(
                h_flex()
                    .gap(px(6.))
                    .text_size(rems(13. / 16.))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(t.text_primary)
                    .child(label)
                    .children(count.map(|count| {
                        mono(div())
                            .text_xs()
                            .font_weight(gpui::FontWeight::NORMAL)
                            .text_color(t.text_muted)
                            .child(count.to_string())
                    })),
            )
            .children(trailing)
    }

    fn render_section_header(label: &'static str) -> gpui::AnyElement {
        Self::section_header_frame(label, None, None).into_any_element()
    }

    fn render_queue_header(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let clear = Key::new(
            "clear-queue",
            Some(Box::new(cx.listener(|this, _, _, cx| {
                this.dispatch(AppCommand::Playback(PlaybackCommand::ClearQueue));
                cx.notify();
            }))),
        )
        .label("Clear");
        Self::section_header_frame(
            "Queue",
            Some(self.tracklist_view.queue_len),
            Some(key_strip(StripForm::Bordered, [clear]).into_any_element()),
        )
        .into_any_element()
    }

    /// Shared row interior used by live list rows and the lifted drag card
    /// so every transition is pixel-identical.
    fn row_content_frame(
        entry: &TrackRowViewModel,
        is_history: bool,
        is_current: bool,
        hovered: bool,
        lifted: bool,
        now_playing: Option<NowPlaying>,
    ) -> Div {
        let t = theme();
        let frame = move || {
            div()
                .flex_none()
                .size(px(ARTWORK_SIZE))
                .rounded_sm()
                .text_xs()
                .when(is_history, |this| this.opacity(0.6))
        };
        let art = artwork(entry.artwork.as_ref(), ObjectFit::Cover, frame);
        let art = if let Some(mark) = now_playing {
            div()
                .relative()
                .flex_none()
                .child(art)
                .child(mark.over_artwork(ARTWORK_SIZE, rems(0.125)))
                .into_any_element()
        } else {
            art
        };

        let grip = if is_current {
            div().flex_none().w(px(GRIP_WIDTH))
        } else {
            let dot_color = if lifted {
                t.text_primary
            } else if hovered {
                t.text_secondary
            } else {
                t.text_faint
            };
            grip_dots(dot_color).when(!lifted, |this| this.cursor(CursorStyle::OpenHand))
        };

        h_flex()
            .h(px(ROW_HEIGHT))
            .flex_none()
            .px(px(ROW_PAD_X))
            .child(grip)
            .child(div().flex_none().w(px(GRIP_GAP)))
            .child(art)
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .pl(px(ROW_GAP))
                    .child(
                        div()
                            .truncate()
                            .text_sm()
                            .text_color(if is_history {
                                t.text_muted
                            } else {
                                t.text_primary
                            })
                            .when(is_current, |this| {
                                this.font_weight(gpui::FontWeight::SEMIBOLD)
                            })
                            .child(entry.title.clone()),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_xs()
                            .text_color(t.text_muted)
                            .child(entry.artist.clone()),
                    ),
            )
    }

    /// `index` is the item index in the virtualized list (for element ids);
    /// `position` is the absolute position on the tracklist tape. Only the
    /// hovered non-current row mounts its remove button; other non-current
    /// rows reserve its width so text does not shift on hover.
    fn render_tracklist_row(
        &self,
        index: usize,
        position: usize,
        entry: &TrackRowViewModel,
        hovered: bool,
        offset_y: f32,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let t = theme();
        let is_dragging = self.tracklist_drag.is_dragging();
        let version = self.tracklist_view.version;
        let head = self.tracklist_view.head;
        let is_current = head == Some(position);
        let is_history = head.is_some_and(|head| position < head);
        let now_playing = is_current.then(|| {
            self.player_view
                .as_ref()
                .map_or(NowPlaying { paused: false }, NowPlaying::of)
        });

        let remove_slot = (!is_current).then(|| {
            if hovered {
                div()
                    .flex_none()
                    .pl(px(ROW_GAP))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(ghost_icon_button(
                        ("tracklist-entry-remove", index),
                        Icon::Close,
                        cx.listener(move |this, _, _, cx| {
                            this.dispatch(AppCommand::Playback(
                                PlaybackCommand::RemoveTracklistEntry { version, position },
                            ));
                            cx.notify();
                        }),
                    ))
            } else {
                div().flex_none().w(px(ROW_GAP + REMOVE_BUTTON_WIDTH))
            }
        });

        let sliding = offset_y.abs() >= 0.5;
        Self::row_content_frame(entry, is_history, is_current, hovered, false, now_playing)
            .id(("tracklist-entry", index))
            .w_full()
            .relative()
            .when(sliding, |this| this.top(px(offset_y)).bg(t.bg_panel))
            .when(!is_dragging, |this| this.cursor_pointer())
            .when(is_current, |this| this.bg(t.ghost_selected))
            .when(!is_current && !is_dragging, |this| {
                this.hover(|style| style.bg(theme().ghost_hover))
            })
            .children(remove_slot)
            .when(!is_current, |this| {
                this.child(
                    div()
                        .absolute()
                        .bottom_0()
                        .left(px(SEPARATOR_INSET))
                        .right_0()
                        .h(px(1.))
                        .bg(t.divider),
                )
            })
            .when(is_current, |this| {
                this.child(
                    div()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .left_0()
                        .w(px(2.))
                        .bg(t.text_primary),
                )
            })
            .when(is_current, |this| {
                this.on_click(cx.listener(move |this, _, _, cx| {
                    this.dispatch(AppCommand::Playback(
                        PlaybackCommand::ActivateTracklistEntry {
                            version,
                            position,
                            play: true,
                        },
                    ));
                    cx.notify();
                }))
            })
            .when(!is_current, |this| {
                this.on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, event: &MouseDownEvent, _, _| {
                        this.press_tracklist_row(version, index, position, event.position);
                    }),
                )
            })
            .into_any_element()
    }
}

#[cfg(test)]
mod tests;
