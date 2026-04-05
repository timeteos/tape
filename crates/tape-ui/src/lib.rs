use std::path::PathBuf;
use std::time::Duration;

use gpui::prelude::*;
use gpui::{
    App, Application, Bounds, Context, FocusHandle, Focusable, KeyBinding, KeyDownEvent, ObjectFit,
    Render, SharedString, Window, WindowBounds, WindowOptions, actions, div, img, px, relative,
    rgb, rgba, size,
};
use tape_app::{AppError, AppShell};
use tape_core::{Track, TrackId};
use tape_playback::{PlaybackSnapshot, PlaybackStatus};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UiError {
    pub message: String,
}

impl UiError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl std::fmt::Display for UiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for UiError {}

impl From<AppError> for UiError {
    fn from(error: AppError) -> Self {
        Self::new(error.message)
    }
}

actions!(
    tape_ui,
    [
        ToggleFilters,
        ToggleTracklist,
        OpenSearch,
        TogglePlayback,
        ClearSearch,
    ]
);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GroupBy {
    Track,
    Album,
    Artist,
}

impl GroupBy {
    fn label(self) -> &'static str {
        match self {
            Self::Track => "Track",
            Self::Album => "Album",
            Self::Artist => "Artist",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TrackSortAttribute {
    Title,
    Album,
    Artist,
    Duration,
}

impl TrackSortAttribute {
    fn label(self) -> &'static str {
        match self {
            Self::Title => "Title",
            Self::Album => "Album",
            Self::Artist => "Artist",
            Self::Duration => "Duration",
        }
    }
}

pub fn run(app_shell: AppShell) -> Result<(), UiError> {
    Application::new().run(move |cx: &mut App| {
        cx.bind_keys([
            KeyBinding::new("ctrl-b", ToggleFilters, Some("Tape")),
            KeyBinding::new("ctrl-alt-b", ToggleTracklist, Some("Tape")),
            KeyBinding::new("ctrl-p", OpenSearch, Some("Tape")),
            KeyBinding::new("space", TogglePlayback, Some("Tape")),
            KeyBinding::new("escape", ClearSearch, Some("TapeSearch")),
        ]);

        let bounds = Bounds::centered(None, size(px(1080.), px(720.)), cx);
        cx.open_window(
            WindowOptions {
                focus: true,
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..Default::default()
            },
            move |window, cx| {
                let view = cx.new(|cx| TapeRoot::new(app_shell, cx));
                view.focus_handle(cx).focus(window);
                view
            },
        )
        .map_err(|error| UiError::new(error.to_string()))
        .expect("failed to open GPUI window");
    });

    Ok(())
}

struct TapeRoot {
    app_shell: AppShell,
    focus_handle: FocusHandle,
    tracks: Vec<Track>,
    selected_track_id: Option<TrackId>,
    playback_snapshot: PlaybackSnapshot,
    search_query: String,
    search_draft: String,
    is_search_modal_open: bool,
    is_filter_panel_open: bool,
    is_tracklist_panel_open: bool,
    group_by: GroupBy,
    sort_attribute: TrackSortAttribute,
    sort_ascending: bool,
    shuffle_enabled: bool,
    repeat_enabled: bool,
    artwork_track_id: Option<TrackId>,
    artwork_path: Option<PathBuf>,
    last_error: Option<String>,
}

impl TapeRoot {
    fn new(app_shell: AppShell, cx: &mut Context<Self>) -> Self {
        let mut this = Self {
            app_shell,
            focus_handle: cx.focus_handle(),
            tracks: Vec::new(),
            selected_track_id: None,
            playback_snapshot: PlaybackSnapshot::default(),
            search_query: String::new(),
            search_draft: String::new(),
            is_search_modal_open: false,
            is_filter_panel_open: false,
            is_tracklist_panel_open: false,
            group_by: GroupBy::Track,
            sort_attribute: TrackSortAttribute::Title,
            sort_ascending: true,
            shuffle_enabled: false,
            repeat_enabled: false,
            artwork_track_id: None,
            artwork_path: None,
            last_error: None,
        };

        this.refresh_tracks();
        this.refresh_playback();

        cx.spawn(async move |this, cx| {
            loop {
                let _ = this.update(cx, |this, cx| {
                    this.refresh_playback();
                    cx.notify();
                });

                cx.background_executor()
                    .timer(Duration::from_millis(250))
                    .await;
            }
        })
        .detach();

        this
    }

    fn refresh_tracks(&mut self) {
        match self.app_shell.search_tracks(&self.search_query) {
            Ok(mut tracks) => {
                sort_tracks(&mut tracks, self.sort_attribute, self.sort_ascending);
                self.tracks = tracks;

                let current_track_id = self
                    .playback_snapshot
                    .selected_track_id
                    .clone()
                    .or_else(|| self.selected_track_id.clone());

                self.selected_track_id = current_track_id
                    .filter(|track_id| self.tracks.iter().any(|track| track.id == *track_id))
                    .or_else(|| self.tracks.first().map(|track| track.id.clone()));

                self.last_error = None;
            }
            Err(error) => self.last_error = Some(error.message),
        }
    }

    fn refresh_playback(&mut self) {
        match self.app_shell.playback_snapshot() {
            Ok(snapshot) => {
                if self.selected_track_id.is_none() {
                    self.selected_track_id = snapshot.selected_track_id.clone();
                }
                self.sync_artwork_with_snapshot(&snapshot);
                self.playback_snapshot = snapshot;
                self.last_error = None;
            }
            Err(error) => self.last_error = Some(error.message),
        }
    }

    fn play_track_by_id(&mut self, track_id: TrackId) {
        match self.app_shell.play_track(&track_id) {
            Ok(snapshot) => {
                self.selected_track_id = Some(track_id);
                self.sync_artwork_with_snapshot(&snapshot);
                self.playback_snapshot = snapshot;
                self.last_error = None;
            }
            Err(error) => self.last_error = Some(error.message),
        }
    }

    fn toggle_playback(&mut self) {
        match self
            .app_shell
            .toggle_playback(self.selected_track_id.as_ref())
        {
            Ok(snapshot) => {
                self.sync_artwork_with_snapshot(&snapshot);
                self.playback_snapshot = snapshot;
                self.last_error = None;
            }
            Err(error) => self.last_error = Some(error.message),
        }
    }

    fn seek_to(&mut self, position_ms: u64) {
        match self.app_shell.seek_playback(position_ms) {
            Ok(snapshot) => {
                self.sync_artwork_with_snapshot(&snapshot);
                self.playback_snapshot = snapshot;
                self.last_error = None;
            }
            Err(error) => self.last_error = Some(error.message),
        }
    }

    fn skip_forward(&mut self) {
        match self.app_shell.skip_playback() {
            Ok(snapshot) => {
                self.sync_artwork_with_snapshot(&snapshot);
                self.playback_snapshot = snapshot;
                self.last_error = None;
            }
            Err(error) => self.last_error = Some(error.message),
        }
    }

    fn restart_current_track(&mut self) {
        match self.app_shell.restart_current_track() {
            Ok(snapshot) => {
                self.sync_artwork_with_snapshot(&snapshot);
                self.playback_snapshot = snapshot;
                self.last_error = None;
            }
            Err(error) => self.last_error = Some(error.message),
        }
    }

    fn open_search_modal(&mut self) {
        self.search_draft = self.search_query.clone();
        self.is_search_modal_open = true;
    }

    fn close_search_modal(&mut self) {
        self.is_search_modal_open = false;
    }

    fn apply_search(&mut self) {
        self.search_query = self.search_draft.trim().to_owned();
        self.refresh_tracks();
        self.close_search_modal();
    }

    fn update_sort(&mut self, attribute: TrackSortAttribute) {
        if self.sort_attribute == attribute {
            self.sort_ascending = !self.sort_ascending;
        } else {
            self.sort_attribute = attribute;
            self.sort_ascending = true;
        }

        self.refresh_tracks();
    }

    fn sync_artwork_with_snapshot(&mut self, snapshot: &PlaybackSnapshot) {
        let current_track_id = snapshot
            .current_track
            .as_ref()
            .map(|track| track.track_id.clone());

        if self.artwork_track_id == current_track_id {
            return;
        }

        self.artwork_track_id = current_track_id.clone();
        self.artwork_path = current_track_id.as_ref().and_then(|track_id| {
            self.app_shell
                .artwork_path_for_track(track_id)
                .ok()
                .flatten()
        });
    }

    fn current_track_title(&self) -> Option<SharedString> {
        self.playback_snapshot
            .current_track
            .as_ref()
            .map(|track| SharedString::from(track.title.clone()))
    }

    fn current_track_artist(&self) -> Option<SharedString> {
        self.playback_snapshot
            .current_track
            .as_ref()
            .map(|track| SharedString::from(track.artist_name.clone()))
    }

    fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.is_search_modal_open {
            return;
        }

        let key = event.keystroke.key.as_str();
        match key {
            "escape" => {
                self.close_search_modal();
                cx.stop_propagation();
                cx.notify();
            }
            "enter" => {
                self.apply_search();
                cx.stop_propagation();
                cx.notify();
            }
            "backspace" => {
                self.search_draft.pop();
                cx.stop_propagation();
                cx.notify();
            }
            _ => {
                let modifiers = event.keystroke.modifiers;
                let allows_text = !modifiers.control
                    && !modifiers.alt
                    && !modifiers.platform
                    && !modifiers.function;

                if allows_text {
                    if let Some(text) = &event.keystroke.key_char {
                        if !text.chars().any(char::is_control) {
                            self.search_draft.push_str(text);
                            cx.stop_propagation();
                            cx.notify();
                        }
                    }
                }
            }
        }
    }

    fn toggle_filters_action(
        &mut self,
        _: &ToggleFilters,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.is_filter_panel_open = !self.is_filter_panel_open;
        cx.notify();
    }

    fn toggle_tracklist_action(
        &mut self,
        _: &ToggleTracklist,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.is_tracklist_panel_open = !self.is_tracklist_panel_open;
        cx.notify();
    }

    fn open_search_action(&mut self, _: &OpenSearch, _window: &mut Window, cx: &mut Context<Self>) {
        self.open_search_modal();
        cx.notify();
    }

    fn clear_search_action(
        &mut self,
        _: &ClearSearch,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_search_modal_open {
            self.close_search_modal();
            cx.stop_propagation();
            cx.notify();
        }
    }

    fn toggle_playback_action(
        &mut self,
        _: &TogglePlayback,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toggle_playback();
        cx.notify();
    }

    fn header_button(
        id: &'static str,
        label: impl Into<SharedString>,
        active: bool,
        on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
    ) -> gpui::AnyElement {
        div()
            .id(id)
            .px_3()
            .py_2()
            .bg(if active { rgb(0x57473a) } else { rgb(0x232a35) })
            .hover(|style| style.bg(rgb(0x344052)))
            .rounded_md()
            .cursor_pointer()
            .text_color(rgb(0xede8dd))
            .child(label.into())
            .on_click(on_click)
            .into_any_element()
    }

    fn render_top_panel(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let Some(title) = self.current_track_title() else {
            return div().into_any_element();
        };

        let artist = self
            .current_track_artist()
            .unwrap_or_else(|| SharedString::from(""));

        let progress = self
            .playback_snapshot
            .current_track
            .as_ref()
            .and_then(|track| track.duration_ms)
            .map(|duration_ms| {
                if duration_ms == 0 {
                    0.0
                } else {
                    self.playback_snapshot.position_ms as f32 / duration_ms as f32
                }
            })
            .unwrap_or(0.0)
            .clamp(0.0, 1.0);

        let duration_ms = self
            .playback_snapshot
            .current_track
            .as_ref()
            .and_then(|track| track.duration_ms);

        let action_label = match self.playback_snapshot.status {
            PlaybackStatus::Playing => "⏸",
            PlaybackStatus::Paused | PlaybackStatus::Stopped => "▶",
        };

        div()
            .w_full()
            .h(px(56.))
            .px_3()
            .mb_2()
            .bg(rgb(0x0f1319))
            .border_b_1()
            .border_color(rgb(0x202833))
            .flex()
            .items_center()
            .gap_3()
            .child(match &self.artwork_path {
                Some(path) => div()
                    .w(px(56.))
                    .h_full()
                    .flex_none()
                    .overflow_hidden()
                    .rounded_md()
                    .child(
                        img(path.clone())
                            .size_full()
                            .object_fit(ObjectFit::Cover)
                            .with_fallback(|| {
                                div()
                                    .size_full()
                                    .bg(rgb(0x49566c))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_color(rgb(0xe7e2d7))
                                    .child("♪")
                                    .into_any_element()
                            }),
                    ),
                None => div()
                    .w(px(56.))
                    .h_full()
                    .flex_none()
                    .bg(rgb(0x49566c))
                    .rounded_md()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(rgb(0xe7e2d7))
                    .child("♪"),
            })
            .child(
                div()
                    .flex_initial()
                    .flex_basis(px(320.))
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .justify_center()
                    .child(
                        div()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .truncate()
                            .child(title),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(rgb(0xc2b7a1))
                            .truncate()
                            .child(artist),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .gap_2()
                    .child(Self::header_button(
                        "previous-track",
                        "⏮",
                        false,
                        cx.listener(|this, _, _, cx| {
                            this.restart_current_track();
                            cx.notify();
                        }),
                    ))
                    .child(Self::header_button(
                        "play-pause",
                        action_label,
                        matches!(self.playback_snapshot.status, PlaybackStatus::Playing),
                        cx.listener(|this, _, _, cx| {
                            this.toggle_playback();
                            cx.notify();
                        }),
                    ))
                    .child(Self::header_button(
                        "next-track",
                        "⏭",
                        false,
                        cx.listener(|this, _, _, cx| {
                            this.skip_forward();
                            cx.notify();
                        }),
                    )),
            )
            .child(
                div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .justify_center()
                    .child(self.render_progress_bar(duration_ms, progress, cx))
                    .child(div().text_xs().text_color(rgb(0xb9b39f)).child(format!(
                            "{} / {}",
                            format_millis(self.playback_snapshot.position_ms),
                            duration_ms
                                .map(format_millis)
                                .unwrap_or_else(|| "--:--".to_owned())
                        ))),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .gap_2()
                    .child(Self::header_button(
                        "shuffle-toggle",
                        "🔀",
                        self.shuffle_enabled,
                        cx.listener(|this, _, _, cx| {
                            this.shuffle_enabled = !this.shuffle_enabled;
                            cx.notify();
                        }),
                    ))
                    .child(Self::header_button(
                        "repeat-toggle",
                        "🔁",
                        self.repeat_enabled,
                        cx.listener(|this, _, _, cx| {
                            this.repeat_enabled = !this.repeat_enabled;
                            cx.notify();
                        }),
                    ))
                    .child(Self::header_button(
                        "queue-toggle",
                        "☰",
                        self.is_tracklist_panel_open,
                        cx.listener(|this, _, _, cx| {
                            this.is_tracklist_panel_open = !this.is_tracklist_panel_open;
                            cx.notify();
                        }),
                    )),
            )
            .into_any_element()
    }

    fn render_progress_bar(
        &self,
        duration_ms: Option<u64>,
        progress: f32,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        const SEGMENT_COUNT: usize = 80;

        let Some(duration_ms) = duration_ms.filter(|duration_ms| *duration_ms > 0) else {
            return div()
                .w_full()
                .h(px(8.))
                .bg(rgb(0x202833))
                .rounded_lg()
                .into_any_element();
        };

        div()
            .w_full()
            .h(px(8.))
            .flex()
            .gap(px(1.))
            .children((0..SEGMENT_COUNT).map(|index| {
                let segment_ratio = (index + 1) as f32 / SEGMENT_COUNT as f32;
                let seek_ratio = (index as f32 + 0.5) / SEGMENT_COUNT as f32;
                let seek_position_ms = (duration_ms as f32 * seek_ratio).round() as u64;

                div()
                    .id(("progress-segment", index))
                    .flex_1()
                    .h_full()
                    .bg(if segment_ratio <= progress {
                        rgb(0xa6583b)
                    } else {
                        rgb(0x202833)
                    })
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(0xc06d49)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.seek_to(seek_position_ms);
                        cx.notify();
                    }))
            }))
            .into_any_element()
    }

    fn render_content_header(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        div()
            .w_full()
            .h(px(36.))
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(Self::header_button(
                        "toggle-tags",
                        "Tags",
                        self.is_filter_panel_open,
                        cx.listener(|this, _, _, cx| {
                            this.is_filter_panel_open = !this.is_filter_panel_open;
                            cx.notify();
                        }),
                    ))
                    .children(
                        [GroupBy::Track, GroupBy::Album, GroupBy::Artist]
                            .into_iter()
                            .enumerate()
                            .map(|(index, group_by)| {
                                let is_selected = self.group_by == group_by;
                                div()
                                    .id(("group-by", index))
                                    .cursor_pointer()
                                    .text_color(if is_selected {
                                        rgb(0xede8dd)
                                    } else {
                                        rgb(0xb2a892)
                                    })
                                    .font_weight(if is_selected {
                                        gpui::FontWeight::SEMIBOLD
                                    } else {
                                        gpui::FontWeight::NORMAL
                                    })
                                    .child(group_by.label())
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.group_by = group_by;
                                        cx.notify();
                                    }))
                            }),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .when(!self.search_query.is_empty(), |this| {
                        this.child(
                            div()
                                .px_2()
                                .py_1()
                                .bg(rgb(0x202833))
                                .rounded_md()
                                .text_sm()
                                .child(format!("\"{}\"", self.search_query)),
                        )
                    })
                    .when(!self.search_query.is_empty(), |this| {
                        this.child(Self::header_button(
                            "clear-search",
                            "Clear",
                            false,
                            cx.listener(|this, _, _, cx| {
                                this.search_query.clear();
                                this.search_draft.clear();
                                this.refresh_tracks();
                                cx.notify();
                            }),
                        ))
                    })
                    .child(Self::header_button(
                        "open-search",
                        "Search",
                        self.is_search_modal_open,
                        cx.listener(|this, _, _, cx| {
                            this.open_search_modal();
                            cx.notify();
                        }),
                    )),
            )
            .into_any_element()
    }

    fn render_sort_header(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        div()
            .w_full()
            .h(px(28.))
            .flex()
            .items_center()
            .text_sm()
            .text_color(rgb(0xc2b7a1))
            .children(
                [
                    (TrackSortAttribute::Title, 0.38_f32),
                    (TrackSortAttribute::Album, 0.28_f32),
                    (TrackSortAttribute::Artist, 0.24_f32),
                ]
                .into_iter()
                .enumerate()
                .map(|(index, (attribute, basis))| {
                    let suffix = if self.sort_attribute == attribute {
                        if self.sort_ascending { " ↑" } else { " ↓" }
                    } else {
                        ""
                    };

                    div()
                        .id(("sort", index))
                        .flex_grow()
                        .flex_basis(relative(basis))
                        .truncate()
                        .text_left()
                        .cursor_pointer()
                        .child(format!("{}{}", attribute.label(), suffix))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.update_sort(attribute);
                            cx.notify();
                        }))
                }),
            )
            .child(
                div()
                    .id(("sort", 999usize))
                    .w(px(88.))
                    .flex_none()
                    .truncate()
                    .text_left()
                    .cursor_pointer()
                    .child(format!(
                        "Duration{}",
                        if self.sort_attribute == TrackSortAttribute::Duration {
                            if self.sort_ascending { " ↑" } else { " ↓" }
                        } else {
                            ""
                        }
                    ))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.update_sort(TrackSortAttribute::Duration);
                        cx.notify();
                    })),
            )
            .into_any_element()
    }

    fn render_track_row(
        &self,
        index: usize,
        track: &Track,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let is_selected = self
            .selected_track_id
            .as_ref()
            .is_some_and(|track_id| *track_id == track.id);
        let is_current = self
            .playback_snapshot
            .selected_track_id
            .as_ref()
            .is_some_and(|track_id| *track_id == track.id);

        let bg = if is_selected {
            rgb(0x394657)
        } else if is_current {
            rgb(0x293340)
        } else {
            rgb(0x161b23)
        };

        let track_id = track.id.clone();
        div()
            .id(("track-row", index))
            .w_full()
            .min_h(px(32.))
            .px_3()
            .py_2()
            .bg(bg)
            .hover(|style| style.bg(rgb(0x24303d)))
            .rounded_md()
            .cursor_pointer()
            .flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .flex_grow()
                    .flex_basis(relative(0.38))
                    .truncate()
                    .text_left()
                    .font_weight(if is_current {
                        gpui::FontWeight::SEMIBOLD
                    } else {
                        gpui::FontWeight::NORMAL
                    })
                    .child(track.title.clone()),
            )
            .child(
                div()
                    .flex_grow()
                    .flex_basis(relative(0.28))
                    .truncate()
                    .text_left()
                    .child(track.album_title.clone().unwrap_or_else(|| "-".to_owned())),
            )
            .child(
                div()
                    .flex_grow()
                    .flex_basis(relative(0.24))
                    .truncate()
                    .text_left()
                    .child(track.artist_name.clone()),
            )
            .child(
                div().w(px(88.)).flex_none().truncate().text_left().child(
                    track
                        .duration_seconds
                        .map(|value| format_seconds(u64::from(value)))
                        .unwrap_or_else(|| "--:--".to_owned()),
                ),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.selected_track_id = Some(track_id.clone());
                this.play_track_by_id(track_id.clone());
                cx.notify();
            }))
            .into_any_element()
    }

    fn render_track_list(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        if self.tracks.is_empty() {
            return div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .text_color(rgb(0xb2a892))
                .child("Import music with `tape-catalog-cli import <path>`.")
                .into_any_element();
        }

        div()
            .flex_1()
            .flex()
            .flex_col()
            .gap_2()
            .overflow_hidden()
            .child(
                div()
                    .text_sm()
                    .text_color(rgb(0xb2a892))
                    .child(format!("{} tracks", self.tracks.len())),
            )
            .child(self.render_sort_header(cx))
            .child(
                div()
                    .id("track-scroll")
                    .flex_1()
                    .h_full()
                    .overflow_y_scroll()
                    .child(
                        div().w_full().flex().flex_col().gap_1().children(
                            self.tracks
                                .iter()
                                .enumerate()
                                .map(|(index, track)| self.render_track_row(index, track, cx)),
                        ),
                    ),
            )
            .into_any_element()
    }

    fn render_filter_panel(&self) -> gpui::AnyElement {
        div()
            .w(px(320.))
            .h_full()
            .flex_none()
            .flex_shrink_0()
            .px_3()
            .py_3()
            .bg(rgb(0x141920))
            .border_r_1()
            .border_color(rgb(0x202833))
            .flex()
            .flex_col()
            .gap_2()
            .child(div().font_weight(gpui::FontWeight::SEMIBOLD).child("Tags"))
            .child(
                div()
                    .text_color(rgb(0xb2a892))
                    .child("Tag filters will appear here."),
            )
            .into_any_element()
    }

    fn render_tracklist_panel(&self) -> gpui::AnyElement {
        div()
            .w(px(320.))
            .h_full()
            .flex_none()
            .flex_shrink_0()
            .px_3()
            .py_3()
            .bg(rgb(0x141920))
            .border_l_1()
            .border_color(rgb(0x202833))
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child("Tracklist"),
            )
            .child(
                div()
                    .text_color(rgb(0xb2a892))
                    .child("The queue is still empty for now."),
            )
            .into_any_element()
    }

    fn render_search_modal(&self) -> gpui::AnyElement {
        if !self.is_search_modal_open {
            return div().into_any_element();
        }

        div()
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .bottom_0()
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .bg(rgba(0x00000099)),
            )
            .child(
                div()
                    .size_full()
                    .flex()
                    .justify_center()
                    .items_center()
                    .child(
                        div()
                            .w(px(420.))
                            .px_4()
                            .py_4()
                            .bg(rgb(0x151b23))
                            .border_1()
                            .border_color(rgb(0x304055))
                            .rounded_xl()
                            .shadow_lg()
                            .flex()
                            .flex_col()
                            .gap_3()
                            .child(
                                div()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .child("Search"),
                            )
                            .child(
                                div()
                                    .w_full()
                                    .min_h(px(40.))
                                    .px_3()
                                    .py_2()
                                    .bg(rgb(0x0e131a))
                                    .border_1()
                                    .border_color(rgb(0x465a75))
                                    .rounded_md()
                                    .child(if self.search_draft.is_empty() {
                                        SharedString::from("Type to search title, album or artist")
                                    } else {
                                        SharedString::from(format!("{}|", self.search_draft))
                                    }),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(rgb(0xb2a892))
                                    .child("Enter applies. Escape closes."),
                            ),
                    ),
            )
            .into_any_element()
    }
}

impl Focusable for TapeRoot {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for TapeRoot {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("tape-root")
            .key_context(if self.is_search_modal_open {
                "TapeSearch"
            } else {
                "Tape"
            })
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(Self::toggle_filters_action))
            .on_action(cx.listener(Self::toggle_tracklist_action))
            .on_action(cx.listener(Self::open_search_action))
            .on_action(cx.listener(Self::toggle_playback_action))
            .on_action(cx.listener(Self::clear_search_action))
            .on_key_down(cx.listener(Self::handle_key_down))
            .size_full()
            .bg(rgb(0x12161d))
            .text_color(rgb(0xede8dd))
            .relative()
            .child(
                div()
                    .size_full()
                    .p_3()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .when(self.playback_snapshot.current_track.is_some(), |this| {
                        this.child(self.render_top_panel(cx))
                    })
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .overflow_hidden()
                            .when(self.is_filter_panel_open, |this| {
                                this.child(self.render_filter_panel())
                            })
                            .child(
                                div()
                                    .flex_1()
                                    .flex_basis(relative(0.))
                                    .overflow_hidden()
                                    .flex()
                                    .flex_col()
                                    .gap_3()
                                    .child(self.render_content_header(cx))
                                    .when_some(self.last_error.clone(), |this, error| {
                                        this.child(
                                            div().text_sm().text_color(rgb(0xe67b6f)).child(error),
                                        )
                                    })
                                    .child(self.render_track_list(cx)),
                            )
                            .when(self.is_tracklist_panel_open, |this| {
                                this.child(self.render_tracklist_panel())
                            }),
                    ),
            )
            .child(self.render_search_modal())
    }
}

fn sort_tracks(tracks: &mut [Track], attribute: TrackSortAttribute, ascending: bool) {
    tracks.sort_by(|left, right| {
        let order = match attribute {
            TrackSortAttribute::Title => normalized(&left.title).cmp(&normalized(&right.title)),
            TrackSortAttribute::Album => normalized_optional(&left.album_title)
                .cmp(&normalized_optional(&right.album_title))
                .then_with(|| normalized(&left.title).cmp(&normalized(&right.title))),
            TrackSortAttribute::Artist => normalized(&left.artist_name)
                .cmp(&normalized(&right.artist_name))
                .then_with(|| normalized(&left.title).cmp(&normalized(&right.title))),
            TrackSortAttribute::Duration => left
                .duration_seconds
                .unwrap_or_default()
                .cmp(&right.duration_seconds.unwrap_or_default())
                .then_with(|| normalized(&left.title).cmp(&normalized(&right.title))),
        };

        if ascending { order } else { order.reverse() }
    });
}

fn normalized(value: &str) -> String {
    value.to_lowercase()
}

fn normalized_optional(value: &Option<String>) -> String {
    value.as_deref().map(normalized).unwrap_or_default()
}

fn format_millis(value_ms: u64) -> String {
    format_seconds(value_ms / 1_000)
}

fn format_seconds(value_seconds: u64) -> String {
    let minutes = value_seconds / 60;
    let seconds = value_seconds % 60;
    format!("{minutes:02}:{seconds:02}")
}
