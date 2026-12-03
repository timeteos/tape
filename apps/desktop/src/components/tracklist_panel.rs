use std::ops::Range;

use gpui::prelude::*;
use gpui::{
    App, Context, DispatchPhase, Div, MouseMoveEvent, ObjectFit, Pixels, Point, ScrollHandle,
    SharedString, Window, canvas, div, px, rems,
};
use tape_app::{AppCommand, PlaybackCommand, PlaybackState, TrackRowViewModel, TracklistVersion};

use crate::components::drag::DragPreview;
use crate::components::scrollbar::Scrollbar;
use crate::components::track_list::artwork;
use crate::components::ui::{
    Key, StripForm, WindowCorners, ghost_icon_button, h_flex, icon, key_strip, mono, v_flex,
};
use crate::components::uniform_list::uniform_list;
use crate::icons::Icon;
use crate::root::{Surface, TapeRoot};
use crate::theme::theme;

/// Height of a tracklist row; the list is virtualized with a fixed height.
const ROW_HEIGHT: f32 = 48.;
const ARTWORK_SIZE: f32 = 36.;
const ROW_GAP: f32 = 10.;
/// The widths of a row's buttons (`track_tag_button`, `ghost_icon_button`),
/// whose room a row keeps without them.
const TAG_BUTTON_WIDTH: f32 = 28.;
const REMOVE_BUTTON_WIDTH: f32 = 22.;
/// Left inset of the separator under a row: past the artwork.
const SEPARATOR_INSET: f32 = 58.;
/// Half-window fetched around the head when following it (matches `crates/app`).
const FOLLOW_RADIUS: usize = 50;
/// Explicit page window returned by `crates/app` (`TRACKLIST_ROWS * 2`).
const PAGE_WINDOW: usize = FOLLOW_RADIUS * 2;
/// Buffer requested before the first visible row when scrolling away from the head.
const SCROLL_LEAD: usize = 25;

/// What is carried while a non-current row is dragged: its tracklist version and position.
#[derive(Clone)]
pub(crate) struct TracklistDrag {
    version: TracklistVersion,
    position: usize,
    title: SharedString,
}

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

impl TapeRoot {
    pub(crate) fn render_tracklist_panel(
        &self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let t = theme();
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
            // The row under the pointer shows its buttons; none under a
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
            div()
                .flex_1()
                .relative()
                .overflow_hidden()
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
                            let hovered = (!covered && !cx.has_active_drag())
                                .then(|| item_at(&handle_for_items, window.mouse_position()))
                                .flatten();
                            hovered_for_items.set(hovered);
                            entity.update(cx, |this, cx| match item {
                                TracklistItem::Row(position) => {
                                    let this = &*this;
                                    let loaded = &this.tracklist_view.visible_range;
                                    if position >= loaded.start
                                        && position < loaded.end
                                        && let Some(row) =
                                            this.tracklist_view.rows.get(position - loaded.start)
                                    {
                                        let hovered = hovered == Some(index);
                                        this.render_tracklist_row(index, position, row, hovered, cx)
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
                // Under a modal or a menu, the list is drawn again when it
                // closes.
                .when(!covered, |this| {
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
            .px(px(10.))
            .gap(px(10.))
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

    /// `index` is the item index in the virtualized list (for element ids);
    /// `position` is the absolute position on the tracklist tape. Only the
    /// row under the pointer (`hovered`) has its buttons; another keeps
    /// their room, and its tag button while the tag menu is its.
    fn render_tracklist_row(
        &self,
        index: usize,
        position: usize,
        entry: &TrackRowViewModel,
        hovered: bool,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let t = theme();
        let version = self.tracklist_view.version;
        let head = self.tracklist_view.head;
        let is_current = head == Some(position);
        let is_history = head.is_some_and(|head| position < head);
        let title: SharedString = entry.title.clone().into();

        let frame = move || {
            div()
                .flex_none()
                .size(px(ARTWORK_SIZE))
                .rounded_sm()
                .text_xs()
                .when(is_history, |this| this.opacity(0.6))
        };
        let artwork = artwork(entry.artwork_path.clone(), ObjectFit::Cover, frame);
        let artwork = if is_current {
            let paused = self
                .player_view
                .as_ref()
                .is_some_and(|player| player.state != PlaybackState::Playing);
            div()
                .relative()
                .flex_none()
                .child(artwork)
                .child(
                    h_flex()
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .rounded_sm()
                        .justify_center()
                        .bg(t.bg_overlay)
                        .child(icon(
                            if paused {
                                Icon::PlayerPause
                            } else {
                                Icon::AudioOn
                            },
                            14.,
                            t.accent,
                        )),
                )
                .into_any_element()
        } else {
            artwork
        };

        // The tag button, then the remove button (not on the current row).
        let buttons_width = if is_current {
            TAG_BUTTON_WIDTH
        } else {
            TAG_BUTTON_WIDTH + ROW_GAP + REMOVE_BUTTON_WIDTH
        };
        let buttons = if hovered {
            h_flex()
                .flex_none()
                .gap(px(ROW_GAP))
                .child(self.track_tags_button(("tracklist-entry-tags", index), entry, cx))
                .when(!is_current, |this| {
                    this.child(ghost_icon_button(
                        ("tracklist-entry-remove", index),
                        Icon::Close,
                        cx.listener(move |this, _, _, cx| {
                            this.dispatch(AppCommand::Playback(
                                PlaybackCommand::RemoveTracklistEntry { version, position },
                            ));
                            cx.notify();
                        }),
                    ))
                })
        } else if self.tag_picker_on(&entry.id) {
            h_flex()
                .flex_none()
                .w(px(buttons_width))
                .child(self.track_tags_button(("tracklist-entry-tags", index), entry, cx))
        } else {
            h_flex().flex_none().w(px(buttons_width))
        };

        h_flex()
            .id(("tracklist-entry", index))
            .relative()
            .w_full()
            .h(px(ROW_HEIGHT))
            .flex_none()
            .px(px(10.))
            .gap(px(ROW_GAP))
            .border_1()
            .border_color(gpui::transparent_black())
            .cursor_pointer()
            .when(is_current, |this| this.bg(t.ghost_selected))
            .when(!is_current, |this| {
                this.hover(|style| style.bg(theme().ghost_hover))
            })
            .child(artwork)
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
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
            .child(buttons)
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
            .when(!is_current, |this| {
                this.on_drag(
                    TracklistDrag {
                        version,
                        position,
                        title: title.clone(),
                    },
                    |drag, _, _, cx| DragPreview::new(&drag.title, cx),
                )
                .drag_over::<TracklistDrag>(|style, _, _, _| {
                    style
                        .bg(theme().ghost_selected)
                        .border_color(theme().accent)
                })
                .on_drop(cx.listener(
                    move |this, dragged: &TracklistDrag, _, cx| {
                        if dragged.version == version && dragged.position != position {
                            this.dispatch(AppCommand::Playback(
                                PlaybackCommand::SwapTracklistEntries {
                                    version,
                                    first: dragged.position,
                                    second: position,
                                },
                            ));
                        }
                        cx.notify();
                    },
                ))
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                this.dispatch(AppCommand::Playback(
                    PlaybackCommand::ActivateTracklistEntry {
                        version,
                        position,
                        play: true,
                    },
                ));
                cx.notify();
            }))
            .into_any_element()
    }
}
