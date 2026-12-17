//! Catalog track rows and the selectable empty-results message.

use std::ops::Range;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::prelude::*;
use gpui::{Context, Div, Pixels, Stateful, Task, div, px, relative, rems};
use tape_app::{
    AppCommand, CatalogCommand, CatalogVersion, CatalogViewModel, ExportScope, MAX_ROWS, Page,
    PlaybackCommand, QueueSource, TrackRowViewModel, TracksViewModel,
};
use tape_core::{TagId, TrackId, TrackSort};

use crate::components::drag::{DraggedTracks, TrackDrag};
use crate::components::rail::{HIT_WIDTH, Rail};
use crate::components::selectable_text::selectable_text;
use crate::components::sort_header::TrackColumnsForFrame;
use crate::components::track_row::{DirectTrackRows, TrackListFrame, TrackListInput};
use crate::components::ui::{anchored_menu, h_flex, icon, mono, v_flex};
use crate::components::uniform_list::UniformList;
use crate::helpers::format_millis;
use crate::icons::Icon;
use crate::root::{Surface, TagPicker, TagTarget, TapeRoot};
use crate::theme::{theme, track_row_height};

const ROW_PADDING_Y: Pixels = px(4.);

impl TapeRoot {
    pub(crate) fn track_playable(&self, track: &TrackRowViewModel) -> bool {
        if let Some(device) = &self.remote.device {
            return self.remote.connected
                && self.catalog_view.availability().is_some_and(|reports| {
                    reports.device.to_string() == *device
                        && track.blob.is_some_and(|id| reports.blobs.contains(&id))
                });
        }
        matches!(track.file, tape_app::FileStatus::Local(_))
    }

    fn track_row_height(&self) -> Pixels {
        track_row_height(self.settings.row_density, self.settings.text_size)
    }

    fn track_data(&self) -> Option<&TracksViewModel> {
        match &self.catalog_view {
            CatalogViewModel::Tracks(data) => Some(data),
            _ => None,
        }
    }

    /// The tag whose order the rows can be dragged to change: the one tag
    /// selected, when its tracks are listed in its order.
    pub(crate) fn reorderable_tag(&self) -> Option<&TagId> {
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
    pub(crate) fn dragged_tracks(
        &self,
        index: usize,
        id: &TrackId,
        title: &str,
        in_panel: bool,
    ) -> TrackDrag {
        let tracks = if self.selection.contains_track(id, in_panel) {
            self.selection.tracks()
        } else {
            vec![id.clone()]
        };
        let label = match tracks.len() {
            1 => title.to_owned().into(),
            count => format!("{count} tracks").into(),
        };
        TrackDrag {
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
        let playable = self.track_playable(track);
        let panel_page = panel_page.cloned();
        let title = track.title.clone();
        let drag_id = track_id.clone();
        let root = cx.entity();
        let drag_root = root.clone();
        let external_root = root;
        row.when(self.selection.contains_track(&track.id, in_panel), |row| {
            row.bg(theme().ghost_selected)
        })
        .on_mouse_down(
            gpui::MouseButton::Right,
            Self::track_context_menu_opener(track, panel_page.clone(), cx),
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
        .on_drag(DraggedTracks::default(), move |dragged, _, _, cx| {
            let drag = drag_root
                .read(cx)
                .dragged_tracks(index, &drag_id, &title, in_panel);
            dragged.start(drag, cx)
        })
        .external_drag_payload(move |dragged: &DraggedTracks, _, cx| {
            let tracks = dragged.get()?.tracks.clone();
            external_root.update(cx, |root, cx| {
                root.stage_external_drag(ExportScope::Tracks(tracks), cx)
            })
        })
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

    pub(crate) fn detail_track_row(
        &self,
        ids: [&'static str; 3],
        index: usize,
        track: &TrackRowViewModel,
        leading: gpui::AnyElement,
        panel_page: &Page,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let t = theme();
        let preview = self
            .catalog_view
            .availability()
            .map(|reports| track.blob.is_some_and(|id| reports.blobs.contains(&id)));
        let available = preview.unwrap_or(matches!(track.file, tape_app::FileStatus::Local(_)));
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
            .when(!available, |row| row.text_color(t.text_muted))
            .hover(|style| style.bg(theme().track_bg_hover))
            .border_b_1()
            .border_color(t.border)
            .cursor_pointer()
            .gap_2()
            .child(match self.now_playing(&track.id) {
                // In the file icon's place, without its actions.
                Some(mark) => h_flex()
                    .size(px(20.))
                    .flex_none()
                    .justify_center()
                    .child(mark.icon())
                    .into_any_element(),
                None if preview.is_some() => h_flex()
                    .size(px(20.))
                    .flex_none()
                    .justify_center()
                    .when(available, |slot| {
                        slot.child(icon(Icon::Check, 14., t.icon_muted))
                    })
                    .into_any_element(),
                None => self.file_status_icon((ids[1], index), track, cx),
            })
            .child(leading)
            // The track's artists, when not the album credit alone, follow
            // the title; a long title keeps most of the line.
            .child(
                h_flex()
                    .flex_grow(1.)
                    .min_w_0()
                    .gap(px(10.))
                    .child(
                        div()
                            .flex_none()
                            .max_w(relative(0.75))
                            .truncate()
                            .child(track.title.clone()),
                    )
                    .when(!track.artist_line.is_empty(), |line| {
                        line.child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_sm()
                                .text_color(t.text_muted)
                                .child(track.artist_line.clone()),
                        )
                    }),
            )
            .child(self.track_tags_button((ids[2], index), track, cx))
            .child(
                mono(div())
                    .flex_none()
                    .text_color(t.text_muted)
                    .child(duration),
            );
        self.track_row_behaviour(row, index, track, Some(panel_page), cx)
            .into_any_element()
    }

    pub(crate) fn render_track_list(
        &self,
        input: Rc<TrackListInput>,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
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

        let notify_id = self.surfaces.id(Surface::Catalog);
        let row_count = window.metadata.total_count;
        let entity = cx.entity().clone();
        let window_entity = entity.clone();
        let row_height = self.track_row_height();

        let columns = Rc::new(TrackColumnsForFrame::new(
            self.settings.columns,
            t.duration_column_width,
        ));
        let frame = Rc::new(TrackListFrame::new(
            window.clone(),
            row_height,
            input,
            notify_id,
        ));
        let playing = self.now_playing_track();
        let scrubbing = self.rails.tracks.is_scrubbing();
        let providing_devices: Rc<[String]> = if scrubbing {
            self.library_info_view
                .devices
                .iter()
                .filter(|device| device.sync.can_provide_files())
                .map(|device| device.id.clone())
                .collect()
        } else {
            Rc::from([])
        };
        let rows = DirectTrackRows::new(
            frame.clone(),
            columns.clone(),
            entity,
            playing,
            scrubbing,
            providing_devices,
        );
        let list = UniformList::direct(
            "track-scroll",
            row_count,
            row_height,
            self.scroll.tracks.clone(),
            rows,
        )
        .inset(HIT_WIDTH)
        .on_visible_range(move |visible, _window, cx| {
            window_entity.update(cx, |this, cx| this.request_rows(visible, cx));
        });
        let list = if scrubbing {
            list
        } else {
            frame.configure_list(list, self.reorderable_tag().is_some(), cx.entity())
        };

        v_flex()
            .flex_1()
            .overflow_hidden()
            .child(self.render_sort_header(track_data, columns, cx))
            .child(
                div()
                    .flex_1()
                    .relative()
                    .overflow_hidden()
                    .child(list)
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
            .child(icon(Icon::Hash, 14., theme().text_primary))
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
            TagTarget::Tracks(_) | TagTarget::Collections(_) => (Default::default(), None),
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
                .when(checked, |this| {
                    this.child(icon(Icon::Check, 12., theme().accent))
                })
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
                                    h_flex().w(px(14.)).flex_none().justify_center().child(icon(
                                        Icon::Plus,
                                        12.,
                                        t.icon_muted,
                                    )),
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
            CatalogViewModel::Home(_) => return None,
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

/// Debounced row fetch while scrubbing the rail: waits for `visible` to stop
/// changing before asking the app for its full window, so fast sweeps send
/// nothing while pausing on a tick loads its true rows and fills any holes.
pub(crate) struct ScrubSettle {
    version: CatalogVersion,
    visible: Range<usize>,
    _task: Task<()>,
}

/// Slightly longer than one 60 Hz frame (~16.7 ms) so continuous drags on
/// vsync-paced pointer streams keep resetting the timer without firing.
const SCRUB_SETTLE_DELAY: Duration = Duration::from_millis(24);

/// The rows of the listing to ask for, so that the rows on screen until a
/// window asked now arrives are loaded.
///
/// - A window `requested` that has the `visible` rows is waited for: asking
///   for another meanwhile would make the app drop its answer, and doing so
///   on each frame would starve the list.
/// - A jump, with none of the visible rows `loaded` and not `preloaded` by
///   rail rows: only them and a screen on each side, which the app answers in
///   a few milliseconds; when rail rows already cover the screen, ask for the
///   full window in one round trip.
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
    preloaded: bool,
) -> Option<Range<usize>> {
    let holds = |window: &Range<usize>, rows: &Range<usize>| {
        window.start <= rows.start && rows.end <= window.end
    };
    if visible.is_empty() || requested.is_some_and(|window| holds(window, visible)) {
        return None;
    }
    let screen = visible.len();
    if !preloaded && (loaded.end <= visible.start || visible.end <= loaded.start) {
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
    // Keep a fast initial top window until scrolling approaches its end, rather
    // than immediately expanding to MAX_ROWS on open. `needed.end` already
    // includes `travel + screen`, so one extra `screen` keeps two screens plus
    // travel ahead of the viewport before expanding.
    let initial_top_margin = screen;
    if loaded.start == 0
        && loaded.end < total
        && loaded.len() >= screen * 2 + initial_top_margin
        && needed.end + initial_top_margin <= loaded.end
    {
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
    pub(crate) fn is_rail_scrubbing(&self) -> bool {
        match &self.catalog_view {
            CatalogViewModel::Tracks(_) => self.rails.tracks.is_scrubbing(),
            CatalogViewModel::Albums(_) => self.rails.albums.is_scrubbing(),
            CatalogViewModel::Artists(_) => self.rails.artists.is_scrubbing(),
            _ => false,
        }
    }

    fn visible_rows_available(&self, visible: &Range<usize>) -> bool {
        match &self.catalog_view {
            CatalogViewModel::Tracks(v) => visible.clone().all(|i| v.window.row_at(i).is_some()),
            CatalogViewModel::Albums(v) => visible.clone().all(|i| v.window.row_at(i).is_some()),
            CatalogViewModel::Artists(v) => visible.clone().all(|i| v.window.row_at(i).is_some()),
            CatalogViewModel::Home(_) => false,
        }
    }

    /// A listing shows these rows: ask for others if they are not loaded.
    /// While scrubbing the rail, wait until the visible range settles before
    /// requesting so fast sweeps send nothing, while pausing loads the true rows.
    pub(crate) fn request_rows(&mut self, visible: Range<usize>, cx: &mut Context<Self>) {
        if self.is_rail_scrubbing() {
            let Some(listing) = self.catalog_view.listing() else {
                self.scrub_settle = None;
                return;
            };
            let version = listing.version;
            let loaded = &listing.visible_range;
            if loaded.start <= visible.start && visible.end <= loaded.end {
                self.scrub_settle = None;
                return;
            }
            if self.requested_rows.as_ref().is_some_and(|pending| {
                pending.rows.start <= visible.start && visible.end <= pending.rows.end
            }) {
                self.scrub_settle = None;
                return;
            }
            if self
                .scrub_settle
                .as_ref()
                .is_some_and(|pending| pending.version == version && pending.visible == visible)
            {
                return;
            }
            let target = visible.clone();
            let task = cx.spawn(async move |this, cx| {
                cx.background_executor().timer(SCRUB_SETTLE_DELAY).await;
                let _ = this.update(cx, |this, _| {
                    if this.scrub_settle.as_ref().is_some_and(|pending| {
                        pending.version == version && pending.visible == target
                    }) {
                        this.scrub_settle = None;
                        this.request_rows_now(target, true);
                    }
                });
            });
            self.scrub_settle = Some(ScrubSettle {
                version,
                visible,
                _task: task,
            });
            return;
        }
        self.scrub_settle = None;
        self.request_rows_now(visible, false);
    }

    fn request_rows_now(&mut self, visible: Range<usize>, settled: bool) {
        let now = Instant::now();
        if settled {
            self.row_motion = ScrollMotion::default();
        } else {
            self.row_motion.observe(now, visible.start);
        }
        let horizon = (self.row_load_times.of(&self.catalog_view))
            .map(|time| time.horizon())
            .unwrap_or_default();
        let travel = self.row_motion.travel(horizon);
        if (self.requested_rows.as_ref())
            .is_some_and(|pending| now.duration_since(pending.sent_at) > PendingRows::PATIENCE)
        {
            self.requested_rows = None;
        }
        let preloaded = self.visible_rows_available(&visible);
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
        let window = window_to_request(&visible, loaded, total, requested, travel, preloaded);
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

#[cfg(test)]
mod tests;
