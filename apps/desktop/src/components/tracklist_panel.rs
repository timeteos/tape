use gpui::prelude::*;
use gpui::{Context, Div, SharedString, div, px};
use tape_app::{AppCommand, PlaybackCommand, PlaybackState, TrackRowViewModel};

use crate::components::scrollbar::render_scrollbar;
use crate::components::track_list::track_artwork;
use crate::components::uniform_list::uniform_list;
use crate::icons::Icon;
use crate::root::TapeRoot;
use crate::theme::theme;

/// Height of a tracklist row; the list is virtualized with a fixed height.
const ROW_HEIGHT: f32 = 48.;
const ARTWORK_SIZE: f32 = 36.;
/// Left inset of the separator under a row: past the artwork.
const SEPARATOR_INSET: f32 = 58.;

/// What is carried while an upcoming row is dragged: its tape position.
#[derive(Clone)]
pub(crate) struct TracklistDrag {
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

/// The small card that follows the pointer during a drag.
struct TracklistDragPreview {
    title: SharedString,
}

impl Render for TracklistDragPreview {
    fn render(&mut self, _window: &mut gpui::Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme();
        div()
            // A drag is laid out outside the window's root element.
            .font_family(crate::assets::FONT_FAMILY)
            .max_w(px(240.))
            .px(px(10.))
            .py(px(6.))
            .rounded_md()
            .bg(t.bg_panel)
            .border_1()
            .border_color(t.border_modal)
            .shadow_md()
            .truncate()
            .text_sm()
            .text_color(t.text_primary)
            .child(self.title.clone())
    }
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

        let header = div()
            .w_full()
            .h(px(32.))
            .flex_none()
            .px(px(10.))
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(Self::icon_image_colored(Icon::ListMusic, 14., t.icon))
                    .child(
                        div()
                            .text_size(px(13.))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.text_primary)
                            .child("Tracklist"),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(t.text_muted)
                            .child(count_label),
                    ),
            )
            .child(self.tracklist_page_buttons(false, cx))
            .child(Self::ghost_text_button(
                "clear-tracklist",
                "Clear",
                cx.listener(|this, _, _, cx| {
                    this.clear_tracklist();
                    cx.notify();
                }),
            ));

        let items = self.tracklist_items();
        let item_count = items.len();

        let body = if item_count == 0 {
            div()
                .flex_1()
                .p_3()
                .flex()
                .items_center()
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
                .child(render_scrollbar(
                    &base_handle,
                    &self.tracklist_scrollbar_drag,
                    notify_id,
                ))
                .into_any_element()
        };

        div()
            .w(t.panel_width)
            .h_full()
            .flex_none()
            .flex_shrink_0()
            .bg(t.bg_panel)
            .border_l_1()
            .border_color(t.border)
            .flex()
            .flex_col()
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

    fn tracklist_page_buttons(&self, added: bool, cx: &mut Context<Self>) -> gpui::AnyElement {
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
        div()
            .flex()
            .children(
                [(false, "‹"), (true, "›")]
                    .into_iter()
                    .map(|(next, label)| {
                        let target = if next {
                            start
                                .saturating_add(50)
                                .min(total.saturating_sub(1) / 50 * 50)
                        } else {
                            start.saturating_sub(50)
                        };
                        Self::ghost_text_button(
                            ("tracklist-page", (added as usize) * 2 + next as usize),
                            label,
                            cx.listener(move |this, _, _, cx| {
                                this.dispatch(AppCommand::Playback(
                                    PlaybackCommand::ReadTracklistPage {
                                        tape_start: Some(if added { tape } else { target }),
                                        added_start: if added { target } else { queue },
                                    },
                                ));
                                cx.notify();
                            }),
                        )
                    }),
            )
            .when(!added, |row| {
                row.child(Self::ghost_text_button(
                    "tracklist-follow",
                    "Current",
                    cx.listener(move |this, _, _, cx| {
                        this.dispatch(AppCommand::Playback(PlaybackCommand::ReadTracklistPage {
                            tape_start: None,
                            added_start: queue,
                        }));
                        cx.notify();
                    }),
                ))
            })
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
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .text_size(px(13.))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(t.text_primary)
                    .child(label)
                    .children(count.map(|count| {
                        div()
                            .text_size(px(12.))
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
        let clear = Self::ghost_text_button(
            "clear-queue",
            "Clear",
            cx.listener(|this, _, _, cx| {
                this.dispatch(AppCommand::Playback(PlaybackCommand::ClearQueue));
                cx.notify();
            }),
        );
        Self::section_header_frame(
            "Queue",
            Some(self.tracklist_view.added_count),
            Some(
                div()
                    .flex()
                    .child(self.tracklist_page_buttons(true, cx))
                    .child(clear)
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

        let tag_menu_track_id = entry.id.clone();
        let tag_menu_track_title = entry.title.clone();
        let tag_button_active = self
            .track_tag_menu
            .as_ref()
            .is_some_and(|menu| menu.track_id == entry.id);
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
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(t.bg_overlay)
                        .child(Self::icon_image_colored(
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
            .child(Self::track_tag_button(
                ("tracklist-entry-tags", index),
                tag_button_active,
                cx.listener(move |this, event: &gpui::ClickEvent, _, cx| {
                    cx.stop_propagation();
                    this.open_track_tag_menu(
                        tag_menu_track_id.clone(),
                        tag_menu_track_title.clone(),
                        event.position(),
                    );
                    cx.notify();
                }),
            ));

        div()
            .id(("tracklist-entry", index))
            .group(group.clone())
            .relative()
            .w_full()
            .h(px(ROW_HEIGHT))
            .flex_none()
            .px(px(10.))
            .gap(px(10.))
            .flex()
            .items_center()
            .border_1()
            .border_color(gpui::transparent_black())
            .cursor_pointer()
            .when(is_current, |this| this.bg(t.ghost_selected))
            .when(!is_current, |this| {
                this.hover(|style| style.bg(theme().ghost_hover))
            })
            .child(artwork)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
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
                            .text_size(px(12.))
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
                        .child(Self::ghost_icon_button(
                            ("tracklist-queue-remove", index),
                            Icon::Close,
                            cx.listener(move |this, _, _, cx| {
                                this.dispatch(AppCommand::Playback(
                                    PlaybackCommand::RemoveQueuedEntry(queued),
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
                        .w(px(3.))
                        .bg(t.accent),
                )
            })
            .when(!is_current, |this| {
                let place = match kind {
                    RowKind::Tape(p) => tape_player::Place::Tape(p),
                    RowKind::Queued(p) => tape_player::Place::Added(p),
                };
                this.on_drag(
                    TracklistDrag {
                        place,
                        title: title.clone(),
                    },
                    |drag, _, _, cx| {
                        let title = drag.title.clone();
                        cx.new(|_| TracklistDragPreview { title })
                    },
                )
                .drag_over::<TracklistDrag>(|style, _, _, _| {
                    style
                        .bg(theme().ghost_selected)
                        .border_color(theme().accent)
                })
                .on_drop(cx.listener(
                    move |this, dragged: &TracklistDrag, _, cx| {
                        if dragged.place != place {
                            this.dispatch(AppCommand::Playback(
                                PlaybackCommand::SwapTracklistPlaces(dragged.place, place),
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
                            PlaybackCommand::ActivateTracklistEntry(position),
                        ));
                    }
                    RowKind::Queued(queued) => {
                        this.dispatch(AppCommand::Playback(PlaybackCommand::ActivateQueuedEntry(
                            queued,
                        )));
                    }
                }
                cx.notify();
            }))
            .into_any_element()
    }
}
