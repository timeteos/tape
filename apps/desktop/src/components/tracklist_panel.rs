use gpui::prelude::*;
use gpui::{Context, Div, SharedString, div, px, rems};
use tape_app::{AppCommand, PlaybackCommand, PlaybackState, TrackRowViewModel, TracklistVersion};

use crate::components::drag::DragPreview;
use crate::components::scrollbar::Scrollbar;
use crate::components::track_list::track_artwork;
use crate::components::ui::{
    Key, StripForm, WindowCorners, ghost_icon_button, h_flex, icon, key_strip, mono, v_flex,
};
use crate::components::uniform_list::uniform_list;
use crate::icons::Icon;
use crate::root::TapeRoot;
use crate::theme::theme;

/// Height of a tracklist row; the list is virtualized with a fixed height.
const ROW_HEIGHT: f32 = 48.;
const ARTWORK_SIZE: f32 = 36.;
/// Left inset of the separator under a row: past the artwork.
const SEPARATOR_INSET: f32 = 58.;

/// What is carried while an upcoming row is dragged: its tracklist version and place.
#[derive(Clone)]
pub(crate) struct TracklistDrag {
    version: TracklistVersion,
    place: tape_player::Place,
    title: SharedString,
}

/// An item of the tracklist's single list.
#[derive(Clone, Copy)]
enum TracklistItem {
    /// The tape row at this position.
    Tape(usize),
    /// The i-th queued track.
    Queued(usize),
    QueueHeader,
    NextHeader,
}

/// What a row stands for.
#[derive(Clone, Copy)]
enum RowKind {
    Tape(usize),
    Queued(usize),
}

impl TapeRoot {
    pub(crate) fn render_tracklist_panel(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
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
                self.tracklist_page_keys(false, cx)
                    .into_iter()
                    .chain([Key::new(
                        "clear-tracklist",
                        Some(Box::new(cx.listener(|this, _, _, cx| {
                            this.clear_tracklist();
                            cx.notify();
                        }))),
                    )
                    .label("Clear")]),
            ));

        let items = self.tracklist_items();
        let item_count = items.len();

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
            let notify_id = entity.entity_id();
            let base_handle = self.tracklist_scroll_handle.0.borrow().base_handle.clone();
            div()
                .flex_1()
                .relative()
                .overflow_hidden()
                .child(uniform_list(
                    "tracklist-scroll",
                    item_count,
                    px(ROW_HEIGHT),
                    self.tracklist_scroll_handle.clone(),
                    move |index, _window, cx| {
                        let Some(item) = items.get(index).copied() else {
                            return div().into_any_element();
                        };
                        entity.update(cx, |this, cx| match item {
                            TracklistItem::Tape(position) => {
                                match this
                                    .tracklist_view
                                    .rows
                                    .get(position - this.tracklist_view.visible_range.start)
                                    .cloned()
                                {
                                    Some(row) => this.render_tracklist_row(
                                        index,
                                        RowKind::Tape(position),
                                        &row,
                                        cx,
                                    ),
                                    None => div().into_any_element(),
                                }
                            }
                            TracklistItem::Queued(queued) => {
                                match this
                                    .tracklist_view
                                    .added
                                    .get(queued - this.tracklist_view.added_range.start)
                                    .cloned()
                                {
                                    Some(row) => this.render_tracklist_row(
                                        index,
                                        RowKind::Queued(queued),
                                        &row,
                                        cx,
                                    ),
                                    None => div().into_any_element(),
                                }
                            }
                            TracklistItem::QueueHeader => this.render_queue_header(cx),
                            TracklistItem::NextHeader => Self::render_section_header("Next up"),
                        })
                    },
                ))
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

    /// The items of the list, in order: the tape, with the queue (under its
    /// header) right after the current track, before the upcoming rows.
    fn tracklist_items(&self) -> Vec<TracklistItem> {
        let view = &self.tracklist_view;
        let tape = view.rows.len();
        let queued = view.added.len();
        // Where the queue goes: after the current track, or first if
        // nothing is playing.
        let queue_at = view.head.map_or(0, |head| {
            (head + 1)
                .saturating_sub(view.visible_range.start)
                .min(tape)
        });
        let mut items = Vec::with_capacity(tape + queued + 2);
        for position in 0..=tape {
            if position == queue_at && queued > 0 {
                items.push(TracklistItem::QueueHeader);
                items.extend(
                    (view.added_range.start..view.added_range.start + queued)
                        .map(TracklistItem::Queued),
                );
                if position < tape {
                    items.push(TracklistItem::NextHeader);
                }
            }
            if position < tape {
                items.push(TracklistItem::Tape(view.visible_range.start + position));
            }
        }
        items
    }

    /// The keys that page through the tape (or the queue): ‹ › and, for the
    /// tape, Current.
    fn tracklist_page_keys(&self, added: bool, cx: &mut Context<Self>) -> Vec<Key> {
        let view = &self.tracklist_view;
        let start = if added {
            view.added_range.start
        } else {
            view.visible_range.start
        };
        let total = if added {
            view.added_count
        } else {
            view.total_count
        };
        let tape = view.visible_range.start;
        let queue = view.added_range.start;
        let pages = [(false, "‹"), (true, "›")].map(|(next, label)| {
            let target = if next {
                start
                    .saturating_add(50)
                    .min(total.saturating_sub(1) / 50 * 50)
            } else {
                start.saturating_sub(50)
            };
            Key::new(
                ("tracklist-page", (added as usize) * 2 + next as usize),
                Some(Box::new(cx.listener(move |this, _, _, cx| {
                    this.dispatch(AppCommand::Playback(PlaybackCommand::ReadTracklistPage {
                        tape_start: Some(if added { tape } else { target }),
                        added_start: if added { target } else { queue },
                    }));
                    cx.notify();
                }))),
            )
            .label(label)
        });
        let current = (!added).then(|| {
            Key::new(
                "tracklist-follow",
                Some(Box::new(cx.listener(move |this, _, _, cx| {
                    this.dispatch(AppCommand::Playback(PlaybackCommand::ReadTracklistPage {
                        tape_start: None,
                        added_start: queue,
                    }));
                    cx.notify();
                }))),
            )
            .label("Current")
        });
        pages.into_iter().chain(current).collect()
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
            Some(self.tracklist_view.added_count),
            Some(
                key_strip(
                    StripForm::Bordered,
                    self.tracklist_page_keys(true, cx)
                        .into_iter()
                        .chain([clear]),
                )
                .into_any_element(),
            ),
        )
        .into_any_element()
    }

    /// `item` is the index in the list (for element ids); `kind` says what
    /// the row is.
    fn render_tracklist_row(
        &self,
        index: usize,
        kind: RowKind,
        entry: &TrackRowViewModel,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let t = theme();
        let version = self.tracklist_view.version;
        let head = self.tracklist_view.head;
        let tape_position = match kind {
            RowKind::Tape(position) => Some(position),
            RowKind::Queued(_) => None,
        };
        let queued_index = match kind {
            RowKind::Queued(queued) => Some(queued),
            RowKind::Tape(_) => None,
        };
        let is_current = tape_position.is_some() && head == tape_position;
        let is_history = tape_position
            .zip(head)
            .is_some_and(|(position, head)| position < head);
        let paused = self
            .player_view
            .as_ref()
            .is_some_and(|player| player.state != PlaybackState::Playing);

        let tag_button_active = self.tag_picker_on(&entry.id);
        let group: SharedString = format!("tracklist-row-{index}").into();
        let title: SharedString = entry.title.clone().into();

        let artwork = div()
            .relative()
            .flex_none()
            .w(px(ARTWORK_SIZE))
            .h(px(ARTWORK_SIZE))
            .rounded_sm()
            .overflow_hidden()
            .when(is_history, |this| this.opacity(0.6))
            .child(track_artwork(entry.artwork_path.clone(), ARTWORK_SIZE))
            .when(is_current, |this| {
                this.child(
                    h_flex()
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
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
            });

        let tag_button = div()
            .flex_none()
            .when(!tag_button_active, |this| {
                this.invisible()
                    .group_hover(group.clone(), |style| style.visible())
            })
            .child(self.track_tags_button(("tracklist-entry-tags", index), entry, cx));

        h_flex()
            .id(("tracklist-entry", index))
            .group(group.clone())
            .relative()
            .w_full()
            .h(px(ROW_HEIGHT))
            .flex_none()
            .px(px(10.))
            .gap(px(10.))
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
            .child(tag_button)
            .when_some(queued_index, |this, queued| {
                this.child(
                    div()
                        .flex_none()
                        .invisible()
                        .group_hover(group.clone(), |style| style.visible())
                        .child(ghost_icon_button(
                            ("tracklist-queue-remove", index),
                            Icon::Close,
                            cx.listener(move |this, _, _, cx| {
                                this.dispatch(AppCommand::Playback(
                                    PlaybackCommand::RemoveQueuedEntry {
                                        version,
                                        index: queued,
                                    },
                                ));
                                cx.notify();
                            }),
                        )),
                )
            })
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
                let place = match kind {
                    RowKind::Tape(p) => tape_player::Place::Tape(p),
                    RowKind::Queued(p) => tape_player::Place::Added(p),
                };
                this.on_drag(
                    TracklistDrag {
                        version,
                        place,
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
                        if dragged.version == version && dragged.place != place {
                            this.dispatch(AppCommand::Playback(
                                PlaybackCommand::SwapTracklistPlaces {
                                    version,
                                    first: dragged.place,
                                    second: place,
                                },
                            ));
                        }
                        cx.notify();
                    },
                ))
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                match kind {
                    RowKind::Tape(position) => {
                        this.dispatch(AppCommand::Playback(
                            PlaybackCommand::ActivateTracklistEntry { version, position },
                        ));
                    }
                    RowKind::Queued(queued) => {
                        this.dispatch(AppCommand::Playback(PlaybackCommand::ActivateQueuedEntry {
                            version,
                            index: queued,
                        }));
                    }
                }
                cx.notify();
            }))
            .into_any_element()
    }
}
