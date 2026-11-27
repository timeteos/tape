//! Catalog track rows and the selectable empty-results message.

use std::ops::Range;
use std::time::{Duration, Instant};

use gpui::prelude::*;
use gpui::{Context, Div, ObjectFit, Pixels, Stateful, div, img, px, rems};
use tape_app::{
    AppCommand, CatalogCommand, CatalogViewModel, MAX_ROWS, Page, PlaybackCommand, QueueSource,
    TagCommand, TrackRowViewModel, TracksViewModel,
};
use tape_core::{Placement, TagId, TrackSort};

use crate::components::drag::{DragPreview, DraggedTracks};
use crate::components::rail::{HIT_WIDTH, Rail};
use crate::components::reveal_text::reveal_text;
use crate::components::selectable_text::selectable_text;
use crate::components::side_panel::DetailView;
use crate::components::sort_header::{
    ALBUM_BASIS, ARTIST_BASIS, NUMBER_WIDTH, TITLE_BASIS, YEAR_WIDTH, fixed, growing,
    track_column_visible,
};
use crate::components::ui::{anchored_menu, h_flex, icon, mono, v_flex};
use crate::components::uniform_list::uniform_list;
use crate::helpers::format_millis;
use crate::icons::Icon;
use crate::root::{TagPicker, TagTarget, TapeRoot};
use crate::theme::{theme, track_row_height};

const ROW_PADDING_Y: Pixels = px(4.);
const ARTWORK_SIZE: f32 = 28.;

impl TapeRoot {
    fn track_row_height(&self) -> Pixels {
        track_row_height(self.settings.row_density, self.settings.text_size)
    }

    pub(crate) fn track_row_artwork(&self, track: &TrackRowViewModel) -> gpui::AnyElement {
        let inner_height = self.track_row_height() - ROW_PADDING_Y * 2.;
        h_flex()
            .w(px(ARTWORK_SIZE))
            .flex_none()
            .justify_center()
            .child(track_artwork(
                track.artwork_path.clone(),
                inner_height.as_f32().min(ARTWORK_SIZE),
            ))
            .into_any_element()
    }

    fn track_data(&self) -> Option<&TracksViewModel> {
        match &self.catalog_view {
            CatalogViewModel::Tracks(data) => Some(data),
            _ => None,
        }
    }

    /// The tag whose order the rows can be dragged to change: the one tag
    /// selected, when its tracks are listed in its order.
    fn reorderable_tag(&self) -> Option<&TagId> {
        let [tag] = self.listed_tags()? else {
            return None;
        };
        let data = self.track_data()?;
        let tag_order = data
            .sort
            .first()
            .is_some_and(|by| by.sort == TrackSort::TagOrder);
        tag_order.then_some(tag)
    }

    /// The tracks a drag of row `index` (`track`) moves: the whole selection
    /// if it is part of it, rows not loaded included, otherwise only it. The
    /// catalog keeps their order.
    fn dragged_tracks(
        &self,
        index: usize,
        track: &TrackRowViewModel,
        in_panel: bool,
    ) -> DraggedTracks {
        let tracks = if self.selection.contains(&track.id, in_panel) {
            self.selection.tracks()
        } else {
            vec![track.id.clone()]
        };
        let label = match tracks.len() {
            1 => track.title.clone().into(),
            count => format!("{count} tracks").into(),
        };
        DraggedTracks {
            from: (!in_panel).then_some(index),
            tracks,
            label,
        }
    }

    /// Shared track row selection, playback, context menu and drag behavior.
    /// Panel rows also support middle-click Play next when the queue has tracks.
    /// `index` is the track's place in the rows shown.
    pub(crate) fn track_row_behaviour(
        &self,
        row: Stateful<Div>,
        index: usize,
        track: &TrackRowViewModel,
        panel_page: Option<&Page>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let in_panel = panel_page.is_some();
        let track_id = track.id.clone();
        // Only a track whose file is on this device can be played.
        let playable = matches!(track.file, tape_app::FileStatus::Local(_));
        let panel_page = panel_page.cloned();
        row.when(self.selection.contains(&track.id, in_panel), |row| {
            row.bg(theme().ghost_selected)
        })
        .on_mouse_down(
            gpui::MouseButton::Right,
            Self::track_context_menu_opener(
                track,
                panel_page.clone(),
                self.catalog_view.version(),
                cx,
            ),
        )
        .when(
            in_panel && playable && self.tracklist_view.total_count > 0,
            |row| {
                let id = track_id.clone();
                row.on_mouse_down(
                    gpui::MouseButton::Middle,
                    cx.listener(move |this, _, _, cx| {
                        this.dispatch(AppCommand::Playback(PlaybackCommand::PlayNext(
                            QueueSource::Track(id.clone()),
                        )));
                        cx.stop_propagation();
                        cx.notify();
                    }),
                )
            },
        )
        .on_drag(
            self.dragged_tracks(index, track, in_panel),
            |dragged, _, _, cx| DragPreview::new(&dragged.label, cx),
        )
        .on_click(cx.listener(move |this, event: &gpui::ClickEvent, _, cx| {
            this.track_clicked(
                index,
                &track_id,
                playable,
                event.modifiers(),
                panel_page.as_ref(),
                cx,
            );
        }))
    }

    pub(crate) fn track_tags_button(
        &self,
        id: impl Into<gpui::ElementId>,
        track: &TrackRowViewModel,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let track_id = track.id.clone();
        Self::track_tag_button(
            id,
            self.tag_picker_on(&track.id),
            cx.listener(move |this, event: &gpui::ClickEvent, window, cx| {
                cx.stop_propagation();
                this.open_tag_picker(
                    TagTarget::Track(track_id.clone()),
                    event.position(),
                    window,
                    cx,
                );
            }),
        )
    }

    /// Back from a page, or out of the panel's full view: it closes the panel.
    pub(crate) fn detail_back_button(
        id: &'static str,
        view: DetailView,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        div()
            .id(id)
            .cursor_pointer()
            .text_sm()
            .text_color(theme().accent)
            .hover(|style| style.text_color(theme().text_primary))
            .child("← Back")
            .on_click(cx.listener(move |this, _, _, cx| {
                if view.in_panel() {
                    this.close_side_panel(cx);
                } else {
                    this.dispatch(AppCommand::Catalog(CatalogCommand::ClosePage));
                    cx.notify();
                }
            }))
    }

    pub(crate) fn detail_track_row(
        &self,
        ids: [&'static str; 3],
        index: usize,
        track: &TrackRowViewModel,
        leading: gpui::AnyElement,
        panel_page: Option<&Page>,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let t = theme();
        // Only a track whose file is on this device can be played.
        let playable = matches!(track.file, tape_app::FileStatus::Local(_));
        let duration = track
            .duration_ms
            .map(format_millis)
            .unwrap_or_else(|| "--:--".to_owned());
        let row = h_flex()
            .id((ids[0], index))
            .w_full()
            .h(self.track_row_height())
            .px(px(12.))
            .py(ROW_PADDING_Y)
            .bg(t.track_bg)
            .when(!playable, |row| row.text_color(t.text_muted))
            .hover(|style| style.bg(theme().track_bg_hover))
            .border_b_1()
            .border_color(t.border)
            .cursor_pointer()
            .gap_2()
            .child(self.file_status_icon((ids[1], index), track, cx))
            .child(leading)
            .child(
                div()
                    .flex_grow(1.)
                    .truncate()
                    .text_left()
                    .child(track.title.clone()),
            )
            .child(self.track_tags_button((ids[2], index), track, cx))
            .child(
                mono(div())
                    .w(t.duration_column_width)
                    .flex_none()
                    .truncate()
                    .text_left()
                    .text_color(t.text_muted)
                    .child(duration),
            );
        self.track_row_behaviour(row, index, track, panel_page, cx)
            .into_any_element()
    }

    pub(crate) fn render_track_row(
        &self,
        index: usize,
        track: &TrackRowViewModel,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let t = theme();
        // Only a track whose file is on this device can be played.
        let playable = matches!(track.file, tape_app::FileStatus::Local(_));
        let duration = track
            .duration_ms
            .map(format_millis)
            .unwrap_or_else(|| "--:--".to_owned());
        let reorderable = self.reorderable_tag().is_some();
        let drop_track_id = track.id.clone();
        let visible = |key| track_column_visible(self.settings.columns, key);
        // The row is hovered whenever one of its cells is; its full text
        // stays inside the row (see the row's `overflow_hidden`).
        let text_cell = |basis, text: gpui::SharedString| {
            reveal_text(
                growing(div(), basis).child(text.clone()),
                text,
                t.track_bg_hover,
            )
        };

        let row = h_flex()
            .id(("track-row", index))
            .w_full()
            .h(self.track_row_height())
            .relative()
            .overflow_hidden()
            .px(px(12.))
            .py(ROW_PADDING_Y)
            .when(!playable, |row| row.text_color(t.text_muted))
            .hover(|style| style.bg(theme().track_bg_hover))
            .border_b_1()
            .border_color(t.border)
            .cursor_pointer()
            .gap(px(8.))
            .child(self.file_status_icon(("track-file-status", index), track, cx))
            .child(self.track_row_artwork(track))
            .child(text_cell(TITLE_BASIS, track.title.clone().into()))
            .when(visible(TrackSort::Album), |row| {
                row.child(text_cell(
                    ALBUM_BASIS,
                    track.album.clone().unwrap_or_default().into(),
                ))
            })
            .when(visible(TrackSort::Artist), |row| {
                row.child(text_cell(ARTIST_BASIS, track.artist.clone().into()))
            })
            .when(visible(TrackSort::Year), |row| {
                row.child(
                    fixed(mono(div()), px(YEAR_WIDTH))
                        .text_color(t.text_muted)
                        .children(track.year.map(|year| year.to_string())),
                )
            })
            .when(visible(TrackSort::TrackNumber), |row| {
                row.child(
                    fixed(mono(div()), px(NUMBER_WIDTH))
                        .text_color(t.text_muted)
                        .children(track.track_number.map(|number| number.to_string())),
                )
            })
            .child(self.track_tags_button(("track-tags", index), track, cx))
            .when(visible(TrackSort::Duration), |row| {
                row.child(fixed(mono(div()), t.duration_column_width).child(duration))
            });
        self.track_row_behaviour(row, index, track, None, cx)
            .when(reorderable, |row| {
                let over_id = drop_track_id.clone();
                row
                    // A line where the tracks would land: above the row when they
                    // come from below it, under it otherwise.
                    .drag_over::<DraggedTracks>(move |style, dragged, _, _| {
                        let Some(from) = dragged.from else {
                            return style;
                        };
                        let accent = theme().accent;
                        if dragged.tracks.contains(&over_id) {
                            style
                        } else if index > from {
                            style.border_b_2().border_color(accent)
                        } else {
                            style.border_t_2().border_b_0().border_color(accent)
                        }
                    })
                    .on_drop(cx.listener(move |this, dragged: &DraggedTracks, _, _| {
                        let Some(from) = dragged.from else { return };
                        if dragged.tracks.contains(&drop_track_id) {
                            return;
                        }
                        let Some(tag_id) = this.reorderable_tag().cloned() else {
                            return;
                        };
                        let placement = if index > from {
                            Placement::After(drop_track_id.clone())
                        } else {
                            Placement::Before(drop_track_id.clone())
                        };
                        this.dispatch(AppCommand::Tags(TagCommand::MoveTracks {
                            tag_id,
                            track_ids: dragged.tracks.clone(),
                            placement,
                        }));
                    }))
            })
            .into_any_element()
    }

    pub(crate) fn render_track_list(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let t = theme();
        let Some(track_data) = self.track_data() else {
            return div().into_any_element();
        };

        let window = &track_data.window;
        if window.metadata.total_count == 0 {
            return h_flex()
                .flex_1()
                .p(px(12.))
                .justify_center()
                .text_color(t.text_muted)
                .child(selectable_text("track-list-empty", "No tracks found."))
                .into_any_element();
        }

        let notify_id = cx.entity().entity_id();
        let rows = window.rows.clone();
        let loaded_from = window.metadata.visible_range.start;
        let row_count = window.metadata.total_count;
        let entity = cx.entity().clone();
        let window_entity = entity.clone();
        let row_height = self.track_row_height();

        v_flex()
            .flex_1()
            .overflow_hidden()
            .child(self.render_sort_header(cx))
            .child(
                div()
                    .flex_1()
                    .relative()
                    .overflow_hidden()
                    .child(
                        uniform_list(
                            "track-scroll",
                            row_count,
                            row_height,
                            self.scroll.tracks.clone(),
                            move |index, _window, cx| {
                                entity.update(cx, |this, cx| {
                                    match index.checked_sub(loaded_from).and_then(|at| rows.get(at))
                                    {
                                        Some(track) => this.render_track_row(index, track, cx),
                                        None => track_placeholder(index, row_height),
                                    }
                                })
                            },
                        )
                        .inset(HIT_WIDTH)
                        .on_visible_range(move |visible, _window, cx| {
                            window_entity.update(cx, |this, _| this.request_rows(visible));
                        }),
                    )
                    .child(
                        Rail {
                            side: self.settings.rail_side,
                            scroll: &self.scroll.tracks,
                            state: &self.rails.tracks,
                            notify_id,
                            rail: &window.metadata.rail,
                            total: row_count,
                        }
                        .render(),
                    ),
            )
            .into_any_element()
    }

    pub(crate) fn track_tag_button(
        id: impl Into<gpui::ElementId>,
        active: bool,
        on_click: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
    ) -> gpui::AnyElement {
        let t = theme();
        h_flex()
            .id(id)
            .w(px(28.))
            .h(px(28.))
            .max_h_full()
            .flex_none()
            .rounded_md()
            .cursor_pointer()
            .justify_center()
            .bg(if active { t.bg_active } else { t.bg_base })
            .hover(|style| style.bg(theme().bg_muted))
            .child(icon(Icon::Tag, 14., theme().text_primary))
            .on_click(on_click)
            .into_any_element()
    }

    /// The tags, as a context menu: a click checks or unchecks one on the
    /// one track, or adds the tracks or the album to it. A new tag is made
    /// for one track.
    pub(crate) fn render_tag_picker_overlay(
        &self,
        menu: &TagPicker,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let t = theme();
        // Only one track's tags are checked.
        let (checked, new_tag_track) = match &menu.target {
            TagTarget::Track(track_id) => (
                if self.track_tags.track_id.as_ref() == Some(track_id) {
                    self.track_tags.tag_ids.iter().cloned().collect()
                } else {
                    std::collections::HashSet::<TagId>::new()
                },
                Some(track_id.clone()),
            ),
            TagTarget::Tracks(_) | TagTarget::Album(_) => (Default::default(), None),
        };
        let tags = self.tags_view.tags.clone();
        let row = |id: (&'static str, usize)| {
            h_flex()
                .id(id)
                .h(px(24.))
                .px(px(6.))
                .gap(px(6.))
                .rounded_sm()
                .text_size(rems(13. / 16.))
        };
        let check_column = |checked: bool| {
            h_flex()
                .w(px(14.))
                .flex_none()
                .justify_center()
                .when(checked, |this| this.child(icon(Icon::Check, 12., theme().accent)))
        };
        anchored_menu(
            menu.position,
            v_flex()
                .id("tag-picker")
                .min_w(px(180.))
                .max_w(px(260.))
                .max_h(px(320.))
                .overflow_y_scroll()
                .p(px(4.))
                .bg(t.bg_surface)
                .border_1()
                .border_color(t.border_modal)
                .rounded_lg()
                .shadow_lg()
                .on_click(|_, _, cx| cx.stop_propagation())
                .when(tags.is_empty(), |this| {
                    this.child(
                        row(("tag-picker-empty", 0))
                            .text_color(t.text_muted)
                            .child("No tags yet"),
                    )
                })
                .children(tags.into_iter().enumerate().map(|(index, tag)| {
                    let tag_id = tag.id.clone();
                    row(("tag-picker-row", index))
                        .cursor_pointer()
                        .text_color(t.text_primary)
                        .hover(|style| style.bg(theme().ghost_hover))
                        .active(|style| style.bg(theme().ghost_selected))
                        .child(check_column(checked.contains(&tag.id)))
                        .child(div().min_w_0().truncate().child(tag.name))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.pick_tag(tag_id.clone(), window, cx);
                        }))
                }))
                .children(new_tag_track.map(|track_id| {
                    v_flex()
                        .child(div().my_1().h(px(1.)).w_full().bg(t.divider))
                        .child(
                            row(("tag-picker-new", 0))
                                .cursor_pointer()
                                .text_color(t.text_primary)
                                .hover(|style| style.bg(theme().ghost_hover))
                                .active(|style| style.bg(theme().ghost_selected))
                                .child(
                                    h_flex()
                                        .w(px(14.))
                                        .flex_none()
                                        .justify_center()
                                        .child(icon(Icon::Plus, 12., t.icon_muted)),
                                )
                                .child("New tag…")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.open_new_tag_modal(Some(track_id.clone()), window, cx);
                                })),
                        )
                })),
            cx.listener(|this, _, window, cx| this.close_overlay(window, cx)),
        )
    }
}

/// How fast a listing scrolls, from its first visible row on each frame.
#[derive(Debug, Default)]
pub(crate) struct ScrollMotion {
    last: Option<(Instant, usize)>,
    /// Rows per second, positive downwards.
    speed: f32,
}

impl ScrollMotion {
    /// Frames further apart than this: the list had stopped in between.
    const STILL: Duration = Duration::from_millis(200);

    /// The first visible row is `first` at `now`.
    pub(crate) fn observe(&mut self, now: Instant, first: usize) {
        if let Some((at, row)) = self.last {
            let elapsed = now.saturating_duration_since(at);
            if elapsed.is_zero() {
                return;
            }
            self.speed = if elapsed > Self::STILL {
                0.0
            } else {
                // Half the last frame, half the earlier ones: it follows
                // a fling within a few frames, and smooths uneven ones.
                let speed = (first as f32 - row as f32) / elapsed.as_secs_f32();
                (self.speed + speed) / 2.0
            };
        }
        self.last = Some((now, first));
    }

    /// The rows the list will have moved by in `time` at this speed:
    /// positive downwards.
    pub(crate) fn travel(&self, time: Duration) -> isize {
        (self.speed * time.as_secs_f32()).round() as isize
    }
}

/// How long the app takes to answer a full window: a running average of the
/// last answers, which starts at 50 ms.
#[derive(Debug, Clone, Copy)]
pub(crate) struct LoadTime(Duration);

impl Default for LoadTime {
    fn default() -> Self {
        Self(Duration::from_millis(50))
    }
}

impl LoadTime {
    pub(crate) fn record(&mut self, took: Duration) {
        let took = took.clamp(Duration::from_millis(5), Duration::from_millis(500));
        self.0 = (self.0 * 3 + took) / 4;
    }

    /// How far ahead to look when asking: two answers and a frame, so a
    /// window asked now arrives before the rows reach its edge.
    fn horizon(self) -> Duration {
        self.0 * 2 + Duration::from_millis(16)
    }
}

/// The load time of each listing: their rows do not cost the same.
#[derive(Debug, Default)]
pub(crate) struct LoadTimes([LoadTime; 3]);

impl LoadTimes {
    fn of(&mut self, view: &CatalogViewModel) -> Option<&mut LoadTime> {
        let index = match view {
            CatalogViewModel::Tracks(_) => 0,
            CatalogViewModel::Albums(_) => 1,
            CatalogViewModel::Artists(_) => 2,
            CatalogViewModel::Home(_)
            | CatalogViewModel::Album { .. }
            | CatalogViewModel::Artist { .. } => return None,
        };
        Some(&mut self.0[index])
    }
}

/// A window of rows asked for and not arrived yet.
#[derive(Debug, Clone)]
pub(crate) struct PendingRows {
    pub(crate) rows: Range<usize>,
    pub(crate) sent_at: Instant,
}

impl PendingRows {
    /// Past this, an answer is not waited for any more (the app may not
    /// answer a window, say while a page is open): the list asks again.
    const PATIENCE: Duration = Duration::from_secs(1);
}

/// The rows of the listing to ask for, so that the rows on screen until a
/// window asked now arrives are loaded.
///
/// - A window `requested` that has the `visible` rows is waited for: asking
///   for another meanwhile would make the app drop its answer, and doing so
///   on each frame would starve the list.
/// - A jump, with none of the visible rows `loaded`: only them and a screen
///   on each side, which the app answers in a few milliseconds; the full
///   window is asked once they are there, unless the list moves on faster
///   than it would load.
/// - Otherwise the rows needed are the visible ones and those the list
///   reaches in `travel` rows (negative upwards: its move until a window
///   asked now arrives), plus one screen ahead while it moves. When the
///   loaded window is a full one and has them, nothing is asked. Else a
///   full window has an eighth of its size behind the needed rows while the
///   list moves (a quarter when it is still) and the rest ahead, in the
///   direction the list moves (when it is still: the direction of the
///   visible rows from the loaded ones), inside the `total` rows.
fn window_to_request(
    visible: &Range<usize>,
    loaded: &Range<usize>,
    total: usize,
    requested: Option<&Range<usize>>,
    travel: isize,
) -> Option<Range<usize>> {
    let holds = |window: &Range<usize>, rows: &Range<usize>| {
        window.start <= rows.start && rows.end <= window.end
    };
    if visible.is_empty() || requested.is_some_and(|window| holds(window, visible)) {
        return None;
    }
    let screen = visible.len();
    if loaded.end <= visible.start || visible.end <= loaded.start {
        return Some(visible.start.saturating_sub(screen)..(visible.end + screen).min(total));
    }
    // The rows needed fit in a window with its rows behind: past that, a
    // guess, not a reason to drop the rows on screen.
    let most = (MAX_ROWS / 2).saturating_sub(screen) as isize;
    let ahead = match travel.signum() {
        0 => 0,
        sign => (travel + sign * screen as isize).clamp(-most, most),
    };
    let reached = |row: usize| row.saturating_add_signed(ahead).min(total);
    let needed = visible.start.min(reached(visible.start))..visible.end.max(reached(visible.end));
    let full = loaded.len() >= MAX_ROWS.min(total);
    if full && holds(loaded, &needed) {
        return None;
    }
    // The rows of a jump, while the list moves on faster than a full window
    // loads (a drag on the rail): a full window would hold up the next
    // jump's rows, as the app does not stop a window it computes.
    if !full && holds(loaded, visible) && travel.unsigned_abs() > MAX_ROWS / 2 {
        return None;
    }
    let down = match ahead.signum() {
        0 => visible.start >= loaded.start,
        sign => sign > 0,
    };
    // Moving, the rows behind are left: an eighth of the window for a turn
    // back, the rest ahead.
    let behind = if ahead == 0 {
        MAX_ROWS / 4
    } else {
        MAX_ROWS / 8
    }
    .min(MAX_ROWS.saturating_sub(needed.len()));
    let start = if down {
        needed.start.saturating_sub(behind)
    } else {
        (needed.end + behind).saturating_sub(MAX_ROWS)
    }
    .min(total.saturating_sub(MAX_ROWS));
    let window = start..start + MAX_ROWS;
    // Already loaded: as full as the listing allows.
    (*loaded != (start..window.end.min(total))).then_some(window)
}

impl TapeRoot {
    /// A listing shows these rows: ask for others if they are not loaded.
    pub(crate) fn request_rows(&mut self, visible: Range<usize>) {
        let now = Instant::now();
        self.row_motion.observe(now, visible.start);
        let horizon = (self.row_load_times.of(&self.catalog_view))
            .map(|time| time.horizon())
            .unwrap_or_default();
        let travel = self.row_motion.travel(horizon);
        if (self.requested_rows.as_ref())
            .is_some_and(|pending| now.duration_since(pending.sent_at) > PendingRows::PATIENCE)
        {
            self.requested_rows = None;
        }
        let Some(listing) = self.catalog_view.listing() else {
            return;
        };
        let version = listing.version;
        let loaded = &listing.visible_range;
        let total = listing.total_count;
        if !(loaded.start <= visible.start && visible.end <= loaded.end) {
            log::debug!("rows {visible:?} on screen, loaded {loaded:?}");
        }
        let requested = self.requested_rows.as_ref().map(|pending| &pending.rows);
        let window = window_to_request(&visible, loaded, total, requested, travel);
        if let Some(window) = window {
            log::info!("asking for rows {window:?} (rows {visible:?} on screen)");
            // Recorded once sent: a window that was not sent is asked again.
            if self.dispatch(AppCommand::Catalog(CatalogCommand::SetRange {
                version,
                range: window.clone(),
            })) {
                self.requested_rows = Some(PendingRows {
                    rows: window,
                    sent_at: now,
                });
            }
        }
    }

    /// A catalog view arrived: if it is the answer to the window asked
    /// for (its rows start there), the list may ask again, and a full
    /// window's load time is recorded. Another view (the data changed) is
    /// not: its answer is still on the way.
    pub(crate) fn rows_arrived(&mut self) {
        let Some(pending) = self.requested_rows.clone() else {
            return;
        };
        let Some(listing) = self.catalog_view.listing() else {
            self.requested_rows = None;
            return;
        };
        if listing.visible_range.start != pending.rows.start {
            return;
        }
        self.requested_rows = None;
        let took = pending.sent_at.elapsed();
        log::info!(
            "rows {:?} arrive after {} ms",
            pending.rows,
            took.as_millis()
        );
        if pending.rows.len() == MAX_ROWS
            && let Some(time) = self.row_load_times.of(&self.catalog_view)
        {
            time.record(took);
        }
    }
}

/// A row whose track is not loaded yet.
fn track_placeholder(index: usize, height: Pixels) -> gpui::AnyElement {
    div()
        .id(("track-row", index))
        .w_full()
        .h(height)
        .border_b_1()
        .border_color(theme().border)
        .into_any_element()
}

/// A square artwork thumbnail of `size` pixels, with a note as fallback.
pub(crate) fn track_artwork(path: Option<std::path::PathBuf>, size: f32) -> gpui::AnyElement {
    artwork(path, ObjectFit::Cover, move || {
        div()
            .w(px(size))
            .h(px(size))
            .flex_none()
            .rounded_sm()
            .text_xs()
    })
}

/// Callers keep the frame's sizing and typography for both images and notes;
/// `fit` places the image in the frame.
pub(crate) fn artwork(
    path: Option<std::path::PathBuf>,
    fit: ObjectFit,
    frame: impl Fn() -> Div + Clone + 'static,
) -> gpui::AnyElement {
    let fallback_frame = frame.clone();
    let fallback = move || {
        let t = theme();
        fallback_frame()
            .bg(t.artwork_fallback_bg)
            .flex()
            .items_center()
            .justify_center()
            .text_color(t.artwork_fallback_text)
            .child("♪")
            .into_any_element()
    };
    match path {
        Some(path) => frame()
            .overflow_hidden()
            .child(
                img(path)
                    .size_full()
                    .object_fit(fit)
                    .with_fallback(fallback),
            )
            .into_any_element(),
        None => fallback(),
    }
}

#[cfg(test)]
mod tests;
