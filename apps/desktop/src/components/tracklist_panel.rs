use std::ops::Range;
use std::time::Instant;

use gpui::prelude::*;
use gpui::{
    App, Context, CursorStyle, DispatchPhase, Div, MouseButton, MouseDownEvent, MouseMoveEvent,
    ObjectFit, Pixels, Point, Rgba, ScrollHandle, ScrollStrategy, Window, canvas, div, px, rems,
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

/// A section of the tracklist, under its header, in the order they show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Section {
    History,
    Current,
    Queue,
    Next,
}

/// Virtual layout of the unified tracklist (O(1) lookup, no materialization):
/// History, Now playing, Queue and Next up, each under its header, as on
/// mobile. A section with no entry shows no header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Layout {
    total: usize,
    head: Option<usize>,
    queue_len: usize,
}

/// A move of the entry at `from` to `to` (counted after the move), in the
/// Queue when `queued`: `MoveTracklistEntry`, as the core makes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Move {
    pub(super) from: usize,
    pub(super) to: usize,
    pub(super) queued: bool,
}

impl Move {
    /// The tape position whose entry shows at `position` once moved.
    pub(super) fn source_of(self, position: usize) -> usize {
        if position == self.to {
            return self.from;
        }
        let without = if position < self.to {
            position
        } else {
            position - 1
        };
        if without < self.from {
            without
        } else {
            without + 1
        }
    }

    /// Where the entry at tape position `source` shows once moved.
    pub(super) fn target_of(self, source: usize) -> usize {
        if source == self.from {
            return self.to;
        }
        let without = if source < self.from {
            source
        } else {
            source - 1
        };
        if without < self.to {
            without
        } else {
            without + 1
        }
    }
}

impl Layout {
    pub(super) fn new(total: usize, head: Option<usize>, queue_len: usize) -> Self {
        let head = head.filter(|head| *head < total);
        let after_head = head.map_or(0, |head| head + 1);
        Self {
            total,
            head,
            queue_len: queue_len.min(total - after_head.min(total)),
        }
    }

    fn from_view(view: &tape_app::TracklistViewModel) -> Self {
        Self::new(view.total_count, view.head, view.queue_len)
    }

    fn after_head(self) -> usize {
        self.head.map_or(0, |head| head + 1)
    }

    /// Each section: its first tape position and its length.
    fn sections(self) -> [(Section, usize, usize); 4] {
        let after_head = self.after_head();
        let next = after_head + self.queue_len;
        [
            (Section::History, 0, self.head.unwrap_or(0)),
            (
                Section::Current,
                self.head.unwrap_or(0),
                usize::from(self.head.is_some()),
            ),
            (Section::Queue, after_head, self.queue_len),
            (Section::Next, next, self.total.saturating_sub(next)),
        ]
    }

    /// The sections shown, with the list index of each one's header.
    fn shown_sections(self) -> impl Iterator<Item = (usize, Section, usize, usize)> {
        let mut index = 0;
        self.sections()
            .into_iter()
            .filter(|(_, _, len)| *len > 0)
            .map(move |(section, first, len)| {
                let header = index;
                index += 1 + len;
                (header, section, first, len)
            })
    }

    pub(super) fn item_count(self) -> usize {
        self.shown_sections().map(|(_, _, _, len)| 1 + len).sum()
    }

    pub(super) fn item_at(self, index: usize) -> Option<TracklistItem> {
        self.shown_sections()
            .find(|(header, _, _, len)| index <= header + len)
            .map(|(header, section, first, len)| {
                if index == header {
                    TracklistItem::Header(section, len)
                } else {
                    TracklistItem::Row(first + index - header - 1)
                }
            })
    }

    /// Virtual list index for a tape position (inverse of `item_at`).
    pub(super) fn index_of(self, position: usize) -> Option<usize> {
        self.shown_sections()
            .find(|(_, _, first, len)| position >= *first && position < first + len)
            .map(|(header, _, first, _)| header + 1 + position - first)
    }

    /// Top Y (in list content coordinates) of a tape position.
    pub(super) fn content_y_of(self, position: usize) -> Option<f32> {
        self.index_of(position).map(|idx| idx as f32 * ROW_HEIGHT)
    }

    /// Tape position at `content_y` px from the top of the list; on a header,
    /// the row immediately under it.
    pub(super) fn position_at_y(self, content_y: f32) -> Option<usize> {
        if self.total == 0 {
            return None;
        }
        let raw_index = (content_y / ROW_HEIGHT).floor().max(0.) as usize;
        match self.item_at(raw_index) {
            Some(TracklistItem::Row(position)) => Some(position),
            Some(TracklistItem::Header(..)) => {
                self.item_at(raw_index + 1).and_then(|item| match item {
                    TracklistItem::Row(position) => Some(position),
                    TracklistItem::Header(..) => None,
                })
            }
            None => Some(self.total - 1),
        }
    }

    /// The layout once `step` is made, or `None` when the core refuses it
    /// (the rules of `Tracklist::move_entry`).
    pub(super) fn moved(self, step: Move) -> Option<Self> {
        let Move { from, to, queued } = step;
        if from >= self.total || to >= self.total || Some(from) == self.head {
            return None;
        }
        // Without the entry, then with it at `to`.
        let head = self.head.map(|head| head - usize::from(from < head));
        let mut queue_end = self.after_head() + self.queue_len;
        queue_end -= usize::from(from < queue_end);
        let head = match head {
            Some(head) if to <= head => {
                if queued {
                    return None;
                }
                queue_end += 1;
                Some(head + 1)
            }
            head if queued => {
                if to > queue_end {
                    return None;
                }
                queue_end += 1;
                head
            }
            head => {
                if to < queue_end {
                    return None;
                }
                head
            }
        };
        let after_head = head.map_or(0, |head| head + 1);
        Some(Self {
            total: self.total,
            head,
            queue_len: queue_end - after_head,
        })
    }

    /// The move that leaves the entry at `from` where it is.
    pub(super) fn staying(self, from: usize) -> Move {
        let after_head = self.after_head();
        Move {
            from,
            to: from,
            queued: from >= after_head && from < after_head + self.queue_len,
        }
    }

    /// Where the entry at `from`, held with its top at `card_top` (content
    /// coordinates), would be dropped: in History, the Queue or Next up,
    /// wherever its place comes nearest the card. It never lands on the
    /// current entry, which the core never moves, nor starts a Queue: with
    /// none, a Queue starts from the track menu. The Queue's only entry keeps
    /// its place in it.
    pub(super) fn drop_target(self, from: usize, card_top: f32) -> Option<Move> {
        if from >= self.total || Some(from) == self.head {
            return None;
        }
        let head = self.head.map(|head| head - usize::from(from < head));
        let mut queue_end = self.after_head() + self.queue_len;
        queue_end -= usize::from(from < queue_end);
        let last = self.total - 1;
        let queue_start = head.map_or(0, |head| head + 1);
        let mut places = Vec::with_capacity(3);
        if let Some(head) = head {
            places.push((false, 0, head));
        }
        if queue_end > queue_start || self.staying(from).queued {
            places.push((true, queue_start, queue_end));
        }
        places.push((false, queue_end, last));
        // Its own place first: another as near (Next up's start, at the end
        // of the Queue) does not take it.
        let staying = self.staying(from);
        let here = (staying, (self.content_y_of(from)? - card_top).abs());
        std::iter::once(Some(here))
            .chain(places.into_iter().map(|(queued, first, end)| {
                // Every place of a section has the same layout around it.
                let moved = self.moved(Move {
                    from,
                    to: first,
                    queued,
                })?;
                let to = moved
                    .position_at_y(card_top + ROW_HEIGHT * 0.5)
                    .unwrap_or(first)
                    .clamp(first, end);
                let top = moved.content_y_of(to)?;
                Some((Move { from, to, queued }, (top - card_top).abs()))
            }))
            .flatten()
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(step, _)| step)
    }

    /// Whether the middle of the current row is in a viewport `height` px
    /// tall, scrolled to `offset_y`. Not measured yet, or with no current
    /// entry, it is taken as shown.
    fn shows_current(self, offset_y: f32, height: f32) -> bool {
        let Some(head) = self.head else {
            return true;
        };
        if height <= 0. {
            return true;
        }
        self.content_y_of(head).is_some_and(|top| {
            let middle = top + offset_y + ROW_HEIGHT * 0.5;
            (0. ..=height).contains(&middle)
        })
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

/// Where a row is drawn.
#[derive(Clone, Copy)]
struct RowPlace {
    /// The item index in the virtualized list (for element ids).
    index: usize,
    /// The absolute position on the tracklist tape.
    position: usize,
    /// The current entry's position, as shown (a held row moves both).
    head: Option<usize>,
}

/// An item of the tracklist's single virtualized list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum TracklistItem {
    /// The tape row at this position.
    Row(usize),
    /// A section's header, and how many entries it has.
    Header(Section, usize),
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
    pub(crate) fn tracklist_entry_at(&self, position: usize) -> Option<&TrackRowViewModel> {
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

        // Scrolled away from the current track, the header offers to go back
        // to it. Clear is Next up's, under Now playing.
        let current_key = (self.tracklist_view.head.is_some() && !self.tracklist_shows_current)
            .then(|| {
                key_strip(
                    StripForm::Bordered,
                    [Key::new(
                        "tracklist-current",
                        Some(Box::new(cx.listener(|this, _, _, cx| {
                            this.scroll_tracklist_to_current();
                            cx.notify();
                        }))),
                    )
                    .label("Current")],
                )
            });
        let header = h_flex()
            .w_full()
            .h(px(36.))
            .flex_none()
            .px(px(10.))
            .justify_between()
            .child(
                mono(h_flex().gap(px(8.)).text_size(rems(11. / 16.)))
                    .child(div().text_color(t.text_faint).child("TRACKLIST"))
                    .child(div().text_color(t.text_muted).child(count_label)),
            )
            .children(current_key);

        // While a row is held or lands, the list shows the tracklist as the
        // move makes it.
        let base = Layout::from_view(&self.tracklist_view);
        let shown_move = self
            .tracklist_drag
            .optimistic_move(self.tracklist_view.version)
            .and_then(|step| Some((base.moved(step)?, step)));
        let layout = shown_move.map_or(base, |(layout, _)| layout);
        let shown_move = shown_move.map(|(_, step)| step);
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
            let range_handle = base_handle.clone();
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

            let hidden_slot = self.tracklist_drag.hidden_slot();
            let gap_opacity = self.tracklist_drag.gap_opacity(now, reduce_motion);
            let held_overlay = self.render_held_row(layout, viewport, now, reduce_motion);

            div()
                .flex_1()
                .relative()
                .overflow_hidden()
                .when(is_active_drag, |this| this.cursor(CursorStyle::ClosedHand))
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
                                    let source_pos = shown_move
                                        .map_or(position, |step| step.source_of(position));
                                    let offset_y =
                                        this.tracklist_drag.displaced_offset_y(source_pos, now);
                                    if let Some(row) = this.tracklist_entry_at(source_pos) {
                                        let hovered = hovered == Some(index);
                                        this.render_tracklist_row(
                                            RowPlace {
                                                index,
                                                position,
                                                head: layout.head,
                                            },
                                            row,
                                            hovered,
                                            offset_y,
                                            cx,
                                        )
                                    } else {
                                        Self::render_tracklist_placeholder(index)
                                    }
                                }
                                TracklistItem::Header(section, len) => {
                                    this.render_section_header(section, len, cx)
                                }
                            })
                        },
                    )
                    .on_visible_range(move |visible, _window, cx| {
                        range_entity.update(cx, |this, cx| {
                            this.ensure_tracklist_page(visible);
                            // Measured now, scrolled as drawn: the header changes
                            // when the current row comes into or out of view.
                            let shows = layout.shows_current(
                                range_handle.offset().y.as_f32(),
                                range_handle.bounds().size.height.as_f32(),
                            );
                            if shows != this.tracklist_shows_current {
                                this.tracklist_shows_current = shows;
                                this.surfaces.notify(Surface::Tracklist, cx);
                            }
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
            .child(div().flex_none().mx_2().mb_1().h(px(1.)).bg(t.divider))
            .child(body)
            .into_any_element()
    }

    /// Brings the current track into view in the tracklist panel, and has
    /// the app send the rows around it again.
    pub(crate) fn scroll_tracklist_to_current(&mut self) {
        let head = self.tracklist_view.head.unwrap_or(0);
        // Follow the current track again, unless its rows are there.
        if !self.tracklist_follows_head || !self.tracklist_view.visible_range.contains(&head) {
            self.requested_tracklist_page = None;
            self.tracklist_follows_head = true;
            self.dispatch(AppCommand::Playback(PlaybackCommand::ReadTracklistPage {
                start: None,
            }));
        }
        let index = Layout::from_view(&self.tracklist_view)
            .index_of(head)
            .unwrap_or(0);
        self.tracklist_scroll_handle
            .scroll_to_item(index, ScrollStrategy::Center);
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

    /// A section's header: Queue and Next up clear what they show (Next
    /// up, all that is to come).
    fn render_section_header(
        &self,
        section: Section,
        len: usize,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let clear = |id: &'static str, command: fn() -> PlaybackCommand| {
            let clear = Key::new(
                id,
                Some(Box::new(cx.listener(move |this, _, _, cx| {
                    this.dispatch(AppCommand::Playback(command()));
                    cx.notify();
                }))),
            )
            .label("Clear");
            key_strip(StripForm::Bordered, [clear]).into_any_element()
        };
        let (label, count, trailing) = match section {
            Section::History => ("History", Some(len), None),
            Section::Current => ("Now playing", None, None),
            Section::Queue => (
                "Queue",
                Some(len),
                Some(clear("clear-queue", || PlaybackCommand::ClearQueue)),
            ),
            Section::Next => (
                "Next up",
                Some(len),
                Some(clear("clear-tracklist", || PlaybackCommand::ClearTracklist)),
            ),
        };
        Self::section_header_frame(label, count, trailing).into_any_element()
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

    /// Only the
    /// hovered non-current row mounts its remove button; other non-current
    /// rows reserve its width so text does not shift on hover.
    fn render_tracklist_row(
        &self,
        RowPlace {
            index,
            position,
            head,
        }: RowPlace,
        entry: &TrackRowViewModel,
        hovered: bool,
        offset_y: f32,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let t = theme();
        let is_dragging = self.tracklist_drag.is_dragging();
        let version = self.tracklist_view.version;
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
            .when(!is_dragging, |this| {
                this.on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                        if version == this.tracklist_view.version {
                            this.open_tracklist_context_menu(position, event, window, cx);
                        }
                    }),
                )
            })
            .into_any_element()
    }
}

#[cfg(test)]
mod tests;
