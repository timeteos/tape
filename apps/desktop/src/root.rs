use std::ops::Range;
use std::path::PathBuf;
use std::time::Instant;

use gpui::prelude::*;
use gpui::{
    App, Bounds, Context, CursorStyle, FocusHandle, Focusable, HitboxBehavior, KeyDownEvent,
    MouseButton, MouseMoveEvent, MouseUpEvent, Pixels, Render, ResizeEdge, ScrollHandle,
    ScrollStrategy, SharedString, Task, Tiling, UniformListScrollHandle, Window, canvas, div,
    point, px, relative, transparent_black,
};
use tape_app::{
    AppCommand, AppView, CatalogFilter, CatalogGroupSort, CatalogQuery, CatalogViewModel,
    CommandSender, DEFAULT_ALBUM_SORT, DownloadPlan, FALLBACK_TRACK_SORT, LibraryInfoViewModel,
    PlayerViewModel, RemovalPlan, SearchPaletteViewModel, Session, SetupCommand, SetupView,
    StateView, StatusViewModel, TagViewModel, TagsViewModel, TapeApp, TapeMode, TrackSortAttribute,
    TrackSortSpec, TrackTagsViewModel, TracklistViewModel,
};

pub(crate) use crate::components::removal_modal::RemovalModal;
use tape_core::{TagId, TrackId};

use crate::search_list::{self, Row, Section};
use tokio::sync::watch;

use crate::components::scrollbar::{ScrollbarDrag, new_scrollbar_drag};

use crate::theme::theme;
use crate::{
    ClearSearch, ImportMusic, Minimize, OpenSearch, OpenSettings, ToggleFilters, TogglePlayback,
    ToggleTracklist, Zoom,
};

// TODO(ui-maint): split this monolithic root view into smaller modules once the surface
// stabilizes. It currently owns window chrome, player controls, library list and modal state.

/// Size of the invisible resize border around the window when using client-side
/// decorations. The user can grab this area to resize the window. Matches the
/// shadow/inset region so the resize handles sit in the transparent padding.
const RESIZE_BORDER_PX: f32 = 6.0;

/// Determine which resize edge (if any) the mouse is over, given the window
/// size and current tiling state. Corners use a 2× hit zone for easier
/// targeting.
fn resize_edge(
    pos: gpui::Point<Pixels>,
    border: Pixels,
    size: gpui::Size<Pixels>,
    tiling: Tiling,
) -> Option<ResizeEdge> {
    let corner = border + border;
    let edge = if pos.y < corner && pos.x < corner && !tiling.top && !tiling.left {
        ResizeEdge::TopLeft
    } else if pos.y < corner && pos.x > size.width - corner && !tiling.top && !tiling.right {
        ResizeEdge::TopRight
    } else if pos.y < border && !tiling.top {
        ResizeEdge::Top
    } else if pos.y > size.height - corner && pos.x < corner && !tiling.bottom && !tiling.left {
        ResizeEdge::BottomLeft
    } else if pos.y > size.height - corner
        && pos.x > size.width - corner
        && !tiling.bottom
        && !tiling.right
    {
        ResizeEdge::BottomRight
    } else if pos.y > size.height - border && !tiling.bottom {
        ResizeEdge::Bottom
    } else if pos.x < border && !tiling.left {
        ResizeEdge::Left
    } else if pos.x > size.width - border && !tiling.right {
        ResizeEdge::Right
    } else {
        return None;
    };
    Some(edge)
}
pub(crate) struct TapeRoot {
    pub(crate) app_shell: TapeApp,
    pub(crate) app_mode: TapeMode,
    pub(crate) app_commands: Option<CommandSender<AppCommand>>,
    pub(crate) setup_commands: Option<CommandSender<SetupCommand>>,
    pub(crate) focus_handle: FocusHandle,
    pub(crate) player_view: Option<PlayerViewModel>,
    pub(crate) catalog_view: CatalogViewModel,
    pub(crate) tracklist_view: TracklistViewModel,
    pub(crate) tags_view: TagsViewModel,
    /// The tags of the track a tag menu shows: valid for it only when the
    /// `track_id` is the menu's.
    pub(crate) track_tags: TrackTagsViewModel,
    pub(crate) status_view: StatusViewModel,
    pub(crate) library_info_view: LibraryInfoViewModel,
    /// What is typed in the search palette.
    pub(crate) search_draft: String,
    pub(crate) is_search_modal_open: bool,
    /// The latest answer of the app; it counts only while its `query` is
    /// the draft.
    pub(crate) search_results: SearchPaletteViewModel,
    /// Per section (artists, albums, tracks): all its items are listed.
    pub(crate) search_expanded: [bool; 3],
    /// The selected row of `search_rows()`.
    pub(crate) search_selected: Option<usize>,
    pub(crate) search_scroll: ScrollHandle,
    pub(crate) is_settings_modal_open: bool,
    pub(crate) is_library_info_modal_open: bool,
    /// When "Leave library" was first clicked: a second click counts only
    /// after a short delay, and the warning shows until then.
    pub(crate) leave_armed_at: Option<std::time::Instant>,
    /// Leaving was dispatched; the last sync can take a few seconds.
    pub(crate) is_leaving_library: bool,
    pub(crate) library_setup_modal: Option<LibrarySetupModal>,
    pub(crate) new_tag_modal: Option<NewTagContext>,
    pub(crate) removal_modal: Option<RemovalModal>,
    /// A download refused for the space it needs.
    pub(crate) no_space: Option<DownloadPlan>,
    pub(crate) is_downloads_modal_open: bool,
    pub(crate) new_tag_draft: String,
    pub(crate) track_tag_menu: Option<TrackTagMenuContext>,
    pub(crate) track_context_menu: Option<TrackContextMenuContext>,
    pub(crate) tag_context_menu: Option<TagContextMenu>,
    /// The tracks selected in the track list (Ctrl/Cmd- or Shift-click),
    /// for its context menu.
    pub(crate) selected_tracks: Vec<TrackId>,
    /// The row a Shift-click extends the selection from.
    pub(crate) selection_anchor: Option<usize>,
    pub(crate) create_library_name: String,
    /// The pairing code being typed in the "Join a library" modal.
    pub(crate) join_code: String,
    pub(crate) is_filter_panel_open: bool,
    pub(crate) is_library_section_collapsed: bool,
    pub(crate) is_tags_section_collapsed: bool,
    pub(crate) is_tracklist_panel_open: bool,

    pub(crate) import_state: ImportState,

    pub(crate) progress_interaction: ProgressInteractionState,
    pub(crate) progress_bar_bounds: Option<Bounds<Pixels>>,
    pub(crate) local_error: Option<String>,
    pub(crate) track_scroll_handle: UniformListScrollHandle,
    pub(crate) tracklist_scroll_handle: UniformListScrollHandle,
    pub(crate) scrollbar_drag: ScrollbarDrag,
    /// Separate from `scrollbar_drag`: every scrollbar's mouse-move handler
    /// scrolls its list while its drag state is set, so sharing one state
    /// would scroll both lists at once.
    pub(crate) tracklist_scrollbar_drag: ScrollbarDrag,
    /// Subscriptions bound to the current core session; replaced (and thereby
    /// cancelled) on every session change.
    session_tasks: Vec<Task<()>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LibrarySetupModal {
    CreateLibrary,
    JoinLibrary,
    ImportMusic,
}

#[derive(Debug, Clone)]
pub(crate) struct NewTagContext {
    pub(crate) track_id: Option<TrackId>,
}

#[derive(Debug, Clone)]
pub(crate) struct TrackTagMenuContext {
    pub(crate) track_id: TrackId,
    pub(crate) track_title: String,
    pub(crate) position: gpui::Point<Pixels>,
}

/// The context menu of a track row (right-click).
#[derive(Debug, Clone)]
pub(crate) struct TrackContextMenuContext {
    pub(crate) track_id: TrackId,
    pub(crate) track_title: String,
    /// What downloading and removing act on: the selection, if the row is
    /// in it, else the track.
    pub(crate) tracks: Vec<TrackId>,
    /// Whether the track's file is on this device: play and queue are
    /// offered only then.
    pub(crate) playable: bool,
    pub(crate) position: gpui::Point<Pixels>,
    /// What downloading and removing `tracks` would do, once counted.
    pub(crate) download: Option<DownloadPlan>,
    pub(crate) removal: Option<RemovalPlan>,
}

/// The context menu of a tag in the sidebar (right-click).
#[derive(Debug, Clone)]
pub(crate) struct TagContextMenu {
    pub(crate) tag: TagViewModel,
    pub(crate) position: gpui::Point<Pixels>,
}

#[derive(Debug, Clone)]
pub(crate) enum ImportState {
    /// Waiting for the user to pick a path.
    Idle,
    /// The system file picker is open.
    PickingPath,
    /// Listing the files of the selected path, for a preview.
    Scanning { path: PathBuf },
    /// Preview of what will be imported.
    Preview { path: PathBuf, audio_files: usize },
    /// The import runs, or has ended: the modal shows its progress, then
    /// what came of it. Closing the modal does not stop it.
    Importing { path: PathBuf },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum ProgressInteractionState {
    Idle,
    Dragging { ratio: f32 },
}

fn initial_views(
    state: &StateView,
) -> (
    TapeMode,
    Option<PlayerViewModel>,
    CatalogViewModel,
    TracklistViewModel,
    TagsViewModel,
    StatusViewModel,
    LibraryInfoViewModel,
) {
    match state {
        StateView::Loading(message) => (
            TapeMode::Loading,
            None,
            CatalogViewModel::default(),
            TracklistViewModel::default(),
            TagsViewModel::default(),
            StatusViewModel {
                last_error: Some(message.clone()),
                ..StatusViewModel::default()
            },
            LibraryInfoViewModel::default(),
        ),
        StateView::Error(error) => (
            TapeMode::Error,
            None,
            CatalogViewModel::default(),
            TracklistViewModel::default(),
            TagsViewModel::default(),
            StatusViewModel {
                last_error: Some(error.clone()),
                ..StatusViewModel::default()
            },
            LibraryInfoViewModel::default(),
        ),
        StateView::Setup(setup) => (
            TapeMode::Setup,
            None,
            CatalogViewModel::default(),
            TracklistViewModel::default(),
            TagsViewModel::default(),
            setup.views.status.view.clone(),
            LibraryInfoViewModel::default(),
        ),
        StateView::App(app) => (
            TapeMode::App,
            app.views.player.view.clone(),
            app.views.catalog.view.clone(),
            app.views.tracklist.view.clone(),
            app.views.tags.view.clone(),
            app.views.status.view.clone(),
            app.views.library_info.view.clone(),
        ),
    }
}

fn command_facades(
    state: &StateView,
) -> (
    Option<CommandSender<AppCommand>>,
    Option<CommandSender<SetupCommand>>,
) {
    match state {
        StateView::Loading(_) => (None, None),
        StateView::Error(_) => (None, None),
        StateView::Setup(setup) => (None, Some(setup.commands.clone())),
        StateView::App(app) => (Some(app.commands.clone()), None),
    }
}

impl TapeRoot {
    pub(crate) fn new(app_shell: TapeApp, cx: &mut Context<Self>) -> Self {
        // Subscribe before reading the initial state so no transition is missed.
        let sessions = app_shell.watch_session();
        let state = app_shell.view_state();
        let (
            app_mode,
            player_view,
            catalog_view,
            tracklist_view,
            tags_view,
            status_view,
            library_info_view,
        ) = initial_views(&state);
        let (app_commands, setup_commands) = command_facades(&state);
        let mut this = Self {
            app_shell,
            app_mode,
            app_commands,
            setup_commands,
            focus_handle: cx.focus_handle(),
            player_view,
            catalog_view,
            tracklist_view,
            tags_view,
            track_tags: TrackTagsViewModel::default(),
            status_view,
            library_info_view,
            search_draft: String::new(),
            is_search_modal_open: false,
            search_results: SearchPaletteViewModel::default(),
            search_expanded: [false; 3],
            search_selected: None,
            search_scroll: ScrollHandle::new(),
            is_settings_modal_open: false,
            is_library_info_modal_open: false,
            leave_armed_at: None,
            is_leaving_library: false,
            library_setup_modal: None,
            new_tag_modal: None,
            removal_modal: None,
            no_space: None,
            is_downloads_modal_open: false,
            new_tag_draft: String::new(),
            track_tag_menu: None,
            track_context_menu: None,
            tag_context_menu: None,
            selected_tracks: Vec::new(),
            selection_anchor: None,
            create_library_name: String::new(),
            join_code: String::new(),
            is_filter_panel_open: true,
            is_library_section_collapsed: false,
            is_tags_section_collapsed: false,
            is_tracklist_panel_open: false,
            import_state: ImportState::Idle,
            progress_interaction: ProgressInteractionState::Idle,
            progress_bar_bounds: None,
            local_error: None,
            track_scroll_handle: UniformListScrollHandle::default(),
            tracklist_scroll_handle: UniformListScrollHandle::default(),
            scrollbar_drag: new_scrollbar_drag(),
            tracklist_scrollbar_drag: new_scrollbar_drag(),
            session_tasks: Vec::new(),
        };

        this.spawn_state_subscriptions(state, cx);
        Self::spawn_session_watch(sessions, cx);

        this
    }

    /// Rebuild the view whenever the app core transitions to a new session
    /// (setup -> app after creating a library, library switch, error, ...), no matter
    /// which thread made the transition.
    fn spawn_session_watch(mut sessions: watch::Receiver<Session>, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            while sessions.changed().await.is_ok() {
                let updated = this.update(cx, |this, cx| {
                    let state = this.app_shell.view_state();
                    this.apply_state_snapshot(&state);
                    this.spawn_state_subscriptions(state, cx);
                    cx.notify();
                });
                if updated.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    fn spawn_state_subscriptions(&mut self, state: StateView, cx: &mut Context<Self>) {
        // Dropping the previous session's tasks cancels them, so subscriptions
        // to a replaced state cannot keep running (and writing stale views).
        self.session_tasks.clear();
        match state {
            // Static per session: a new message is a new session.
            StateView::Loading(_) | StateView::Error(_) => {}
            StateView::Setup(setup) => self.spawn_setup_subscriptions(setup.views, cx),
            StateView::App(app) => {
                // Player position updates are pushed by the core while playing.
                self.spawn_app_subscriptions(app.views, cx);
            }
        }
    }

    fn spawn_setup_subscriptions(&mut self, setup: SetupView, cx: &mut Context<Self>) {
        let mut status_updates = setup.status.updates;

        self.session_tasks.push(cx.spawn(async move |this, cx| {
            loop {
                if status_updates.changed().await.is_err() {
                    break;
                }
                let next_view = status_updates.borrow().clone();
                let _ = this.update(cx, |this, cx| {
                    this.status_view = next_view;
                    this.local_error = None;
                    cx.notify();
                });
            }
        }));
    }

    fn spawn_app_subscriptions(&mut self, app: AppView, cx: &mut Context<Self>) {
        let mut player_updates = app.player.updates;
        let mut catalog_updates = app.catalog.updates;
        let mut tracklist_updates = app.tracklist.updates;
        let mut search_updates = app.search_palette.updates;
        let mut tags_updates = app.tags.updates;
        let mut track_tags_updates = app.track_tags.updates;
        let mut status_updates = app.status.updates;
        let mut library_info_updates = app.library_info.updates;

        self.session_tasks.push(cx.spawn(async move |this, cx| {
            loop {
                if player_updates.changed().await.is_err() {
                    break;
                }

                let next_view = player_updates.borrow().clone();
                let _ = this.update(cx, |this, cx| {
                    this.player_view = next_view;
                    this.local_error = None;
                    cx.notify();
                });
            }
        }));

        self.session_tasks.push(cx.spawn(async move |this, cx| {
            loop {
                if catalog_updates.changed().await.is_err() {
                    break;
                }

                let next_view = catalog_updates.borrow().clone();
                let _ = this.update(cx, |this, cx| {
                    let should_keep_scroll = matches!(
                        &next_view,
                        CatalogViewModel::Tracks(data) if data.visible_range.start > 0
                    );
                    this.catalog_view = next_view;
                    this.local_error = None;
                    if !should_keep_scroll {
                        this.track_scroll_handle
                            .scroll_to_item(0, ScrollStrategy::Top);
                    }

                    cx.notify();
                });
            }
        }));

        self.session_tasks.push(cx.spawn(async move |this, cx| {
            loop {
                if tracklist_updates.changed().await.is_err() {
                    break;
                }

                let next_view = tracklist_updates.borrow().clone();
                let _ = this.update(cx, |this, cx| {
                    this.tracklist_view = next_view;
                    this.local_error = None;
                    cx.notify();
                });
            }
        }));

        self.session_tasks.push(cx.spawn(async move |this, cx| {
            loop {
                if search_updates.changed().await.is_err() {
                    break;
                }

                let next_view = search_updates.borrow().clone();
                let _ = this.update(cx, |this, cx| {
                    // The answer to an older text is not shown.
                    if this.is_search_modal_open && next_view.query == this.search_draft {
                        this.search_results = next_view;
                        this.search_expanded = [false; 3];
                        this.search_selected = search_list::first_selectable(&this.search_rows());
                        this.search_scroll.scroll_to_item(0);
                        cx.notify();
                    }
                });
            }
        }));

        self.session_tasks.push(cx.spawn(async move |this, cx| {
            loop {
                if tags_updates.changed().await.is_err() {
                    break;
                }

                let next_view = tags_updates.borrow().clone();
                let _ = this.update(cx, |this, cx| {
                    this.tags_view = next_view;
                    this.local_error = None;
                    cx.notify();
                });
            }
        }));

        self.session_tasks.push(cx.spawn(async move |this, cx| {
            loop {
                if track_tags_updates.changed().await.is_err() {
                    break;
                }

                let next_view = track_tags_updates.borrow().clone();
                let _ = this.update(cx, |this, cx| {
                    this.track_tags = next_view;
                    cx.notify();
                });
            }
        }));

        self.session_tasks.push(cx.spawn(async move |this, cx| {
            loop {
                if status_updates.changed().await.is_err() {
                    break;
                }

                let next_view = status_updates.borrow().clone();
                let _ = this.update(cx, |this, cx| {
                    // The core clears the error when it starts leaving, so
                    // an error while leaving means that leaving failed.
                    if this.is_leaving_library && next_view.last_error.is_some() {
                        this.is_leaving_library = false;
                        this.leave_armed_at = None;
                    }
                    this.status_view = next_view;
                    this.local_error = None;
                    cx.notify();
                });
            }
        }));

        self.session_tasks.push(cx.spawn(async move |this, cx| {
            loop {
                if library_info_updates.changed().await.is_err() {
                    break;
                }

                let next_view = library_info_updates.borrow().clone();
                let _ = this.update(cx, |this, cx| {
                    this.library_info_view = next_view;
                    this.local_error = None;
                    cx.notify();
                });
            }
        }));
    }

    fn apply_state_snapshot(&mut self, state: &StateView) {
        let (
            app_mode,
            player_view,
            catalog_view,
            tracklist_view,
            tags_view,
            status_view,
            library_info_view,
        ) = initial_views(state);

        self.app_mode = app_mode;
        if app_mode == TapeMode::App {
            self.library_setup_modal = None;
        } else {
            // Left the library (or it closed): no modal of it stays open.
            self.close_library_info_modal();
            self.is_settings_modal_open = false;
        }
        self.is_leaving_library = false;
        self.leave_armed_at = None;
        self.player_view = player_view;
        self.catalog_view = catalog_view;
        self.tracklist_view = tracklist_view;
        self.close_search_modal();
        self.tags_view = tags_view;
        self.status_view = status_view;
        self.library_info_view = library_info_view;
        let (app_commands, setup_commands) = command_facades(state);
        self.app_commands = app_commands;
        self.setup_commands = setup_commands;
        self.is_filter_panel_open = true;
        self.is_tracklist_panel_open = false;
        self.removal_modal = None;
        self.no_space = None;
        self.is_downloads_modal_open = false;
        self.track_tag_menu = None;
        self.track_context_menu = None;
        self.tag_context_menu = None;
        self.selected_tracks.clear();
        self.selection_anchor = None;
    }

    pub(crate) fn dispatch(&mut self, command: AppCommand) {
        let Some(commands) = self.app_commands.as_ref() else {
            self.local_error = Some("app commands are not available in the active mode".to_owned());
            return;
        };

        // Dispatch only enqueues: the command runs on the app's controller task,
        // results arrive through the view-model subscriptions and failures are
        // reported in `status_view.last_error`.
        if let Err(error) = commands.dispatch(command) {
            self.local_error = Some(error.message);
        }
    }

    pub(crate) fn dispatch_setup(&mut self, command: SetupCommand) {
        let Some(commands) = self.setup_commands.as_ref() else {
            self.local_error =
                Some("setup commands are not available in the active mode".to_owned());
            return;
        };

        if let Err(error) = commands.dispatch(command) {
            self.local_error = Some(error.message);
        }
    }

    pub(crate) fn activate_track_from_view(&mut self, track_id: impl Into<tape_core::TrackId>) {
        self.dispatch(AppCommand::PlayTrack(track_id.into()));
    }

    pub(crate) fn toggle_playback(&mut self) {
        self.dispatch(AppCommand::TogglePlayback);
    }

    pub(crate) fn seek_to(&mut self, position_ms: u64) {
        self.dispatch(AppCommand::Seek(position_ms));
    }

    pub(crate) fn skip_forward(&mut self) {
        self.dispatch(AppCommand::Skip);
    }

    pub(crate) fn previous_track(&mut self) {
        self.dispatch(AppCommand::Previous);
    }

    pub(crate) fn clear_tracklist(&mut self) {
        self.dispatch(AppCommand::ClearTracklist);
    }

    pub(crate) fn toggle_tracklist_panel(&mut self) {
        let was_open = self.is_tracklist_panel_open;
        self.is_tracklist_panel_open = !self.is_tracklist_panel_open;

        if !was_open && self.is_tracklist_panel_open {
            // Bring the current track into view.
            let head = self.tracklist_view.head.unwrap_or(0);
            self.tracklist_scroll_handle
                .scroll_to_item(head, ScrollStrategy::Center);
        }
    }

    /// Opens the search palette, empty. The app's answer goes back to the
    /// empty text too: it publishes only answers that differ from the last
    /// one, so typing again the text of the last session would otherwise
    /// get no answer.
    pub(crate) fn open_search_modal(&mut self) {
        self.reset_search();
        self.dispatch(AppCommand::SearchPalette(String::new()));
        self.is_settings_modal_open = false;
        self.close_library_info_modal();
        self.is_search_modal_open = true;
    }

    /// Closes the palette and forgets what it held.
    pub(crate) fn close_search_modal(&mut self) {
        self.is_search_modal_open = false;
        self.reset_search();
    }

    fn reset_search(&mut self) {
        self.search_draft.clear();
        self.search_results = SearchPaletteViewModel::default();
        self.search_expanded = [false; 3];
        self.search_selected = None;
    }

    /// The rows the palette lists for the answer it holds.
    pub(crate) fn search_rows(&self) -> Vec<Row> {
        search_list::display_rows(
            [
                self.search_results.artists.len(),
                self.search_results.albums.len(),
                self.search_results.tracks.len(),
            ],
            self.search_expanded,
        )
    }

    /// The draft changed: ask for what it finds. An empty draft shows
    /// nothing at once.
    fn search_draft_changed(&mut self) {
        if self.search_draft.is_empty() {
            self.search_results = SearchPaletteViewModel::default();
            self.search_expanded = [false; 3];
            self.search_selected = None;
        }
        self.dispatch(AppCommand::SearchPalette(self.search_draft.clone()));
    }

    pub(crate) fn move_search_selection(&mut self, forward: bool) {
        let rows = self.search_rows();
        self.search_selected = search_list::move_selection(&rows, self.search_selected, forward);
        if let Some(row) = self.search_selected {
            self.search_scroll.scroll_to_item(row);
        }
    }

    /// Runs the row: opens an artist, an album or a track's album and
    /// closes the palette; "show more" expands its section instead.
    pub(crate) fn activate_search_row(&mut self, row: usize) {
        let Some(&row) = self.search_rows().get(row) else {
            return;
        };
        match row {
            Row::Header(_) => {}
            Row::ShowMore { section, .. } => {
                self.search_expanded[section.slot()] = true;
                // Rest on the first item that was hidden.
                let rows = self.search_rows();
                self.search_selected = rows.iter().position(|r| {
                    matches!(r, Row::Item { section: s, index }
                        if *s == section && *index == search_list::PREVIEW_ITEMS)
                });
            }
            Row::Item { section, index } => {
                match section {
                    Section::Artists => {
                        if let Some(artist) = self.search_results.artists.get(index) {
                            let id = artist.id.clone();
                            self.show_artist(id);
                        }
                    }
                    Section::Albums => {
                        if let Some(album) = self.search_results.albums.get(index) {
                            let id = album.id.clone();
                            self.show_album(id);
                        }
                    }
                    Section::Tracks => {
                        if let Some(track) = self.search_results.tracks.get(index) {
                            match track.album_id.clone() {
                                Some(album) => self.show_album(album),
                                None => self.show_artist(track.artist_id.clone()),
                            }
                        }
                    }
                }
                self.close_search_modal();
            }
        }
    }

    /// Middle click on a track row plays it next; the app refuses a track
    /// that is not on this device. Other rows do nothing.
    pub(crate) fn play_search_row_next(&mut self, row: usize) {
        let Some(Row::Item {
            section: Section::Tracks,
            index,
        }) = self.search_rows().get(row).copied()
        else {
            return;
        };
        if let Some(track) = self.search_results.tracks.get(index) {
            let id = track.id.clone();
            self.dispatch(AppCommand::PlayNext(id));
        }
    }

    pub(crate) fn open_new_tag_modal(&mut self, track_id: Option<TrackId>) {
        self.new_tag_modal = Some(NewTagContext { track_id });
        self.new_tag_draft.clear();
        self.is_search_modal_open = false;
        self.is_settings_modal_open = false;
        self.close_library_info_modal();
    }

    pub(crate) fn close_new_tag_modal(&mut self) {
        self.new_tag_modal = None;
        self.new_tag_draft.clear();
    }

    /// Before another modal opens.
    pub(crate) fn close_menus_and_modals(&mut self) {
        self.close_new_tag_modal();
        self.close_search_modal();
        self.is_settings_modal_open = false;
        self.close_library_info_modal();
        self.close_downloads_modal();
        self.removal_modal = None;
        self.no_space = None;
        self.track_tag_menu = None;
        self.track_context_menu = None;
        self.tag_context_menu = None;
    }

    pub(crate) fn open_track_tag_menu(
        &mut self,
        track_id: TrackId,
        track_title: String,
        position: gpui::Point<Pixels>,
    ) {
        self.dispatch(AppCommand::LoadTrackTags(track_id.clone()));
        self.track_tag_menu = Some(TrackTagMenuContext {
            track_id,
            track_title,
            position,
        });
    }

    pub(crate) fn close_track_tag_menu(&mut self) {
        self.track_tag_menu = None;
    }

    pub(crate) fn toggle_track_tag_from_menu(&mut self, tag_id: TagId) {
        // The checks follow the tags the app republishes.
        let Some(track_id) = self.track_tag_menu.as_ref().map(|m| m.track_id.clone()) else {
            return;
        };
        self.dispatch(AppCommand::ToggleTrackTag { track_id, tag_id });
    }

    pub(crate) fn apply_new_tag(&mut self) {
        let name = self.new_tag_draft.trim().to_owned();
        if name.is_empty() {
            self.local_error = Some("Tag name cannot be empty.".to_owned());
            return;
        }

        let track_id = self
            .new_tag_modal
            .as_ref()
            .and_then(|context| context.track_id.clone());
        let command = if let Some(track_id) = track_id {
            AppCommand::CreateTag {
                name,
                track_id: Some(track_id),
            }
        } else {
            AppCommand::CreateTag {
                name,
                track_id: None,
            }
        };
        self.dispatch(command);
        self.close_new_tag_modal();
    }

    pub(crate) fn update_sort(&mut self, attribute: TrackSortAttribute) {
        let sort = match &self.catalog_view {
            CatalogViewModel::Tracks(tracks) => {
                [attribute, tracks.sort[0], tracks.sort[1], tracks.sort[2]]
            }
            _ => prepend_track_sort(attribute, FALLBACK_TRACK_SORT),
        };
        self.set_catalog_query(CatalogGroupSort::Track(sort), 0..200);
    }

    pub(crate) fn progress_ratio(&self) -> f32 {
        match self.progress_interaction {
            ProgressInteractionState::Dragging { ratio } => ratio,
            ProgressInteractionState::Idle => self
                .player_view
                .as_ref()
                .and_then(|player| {
                    player
                        .duration_ms
                        .map(|duration_ms| (player.position_ms, duration_ms))
                })
                .map(|duration_ms| {
                    if duration_ms.1 == 0 {
                        0.0
                    } else {
                        duration_ms.0 as f32 / duration_ms.1 as f32
                    }
                })
                .unwrap_or(0.0)
                .clamp(0.0, 1.0),
        }
    }

    pub(crate) fn progress_display_position_ms(&self) -> u64 {
        match self.progress_interaction {
            ProgressInteractionState::Dragging { ratio } => self
                .player_view
                .as_ref()
                .and_then(|player| player.duration_ms)
                .map(|duration_ms| ((duration_ms as f32) * ratio.clamp(0.0, 1.0)).round() as u64)
                .unwrap_or_else(|| {
                    self.player_view
                        .as_ref()
                        .map_or(0, |player| player.position_ms)
                }),
            ProgressInteractionState::Idle => self
                .player_view
                .as_ref()
                .map_or(0, |player| player.position_ms),
        }
    }

    pub(crate) fn progress_ratio_for_position(&self, position: gpui::Point<Pixels>) -> Option<f32> {
        let bounds = self.progress_bar_bounds?;
        if bounds.size.width <= px(0.0) {
            return None;
        }

        Some(((position.x - bounds.origin.x) / bounds.size.width).clamp(0.0, 1.0))
    }

    pub(crate) fn start_progress_drag(&mut self, position: gpui::Point<Pixels>) {
        if self
            .player_view
            .as_ref()
            .and_then(|player| player.duration_ms)
            .is_none()
        {
            return;
        }

        if let Some(ratio) = self.progress_ratio_for_position(position) {
            self.progress_interaction = ProgressInteractionState::Dragging { ratio };
        }
    }

    pub(crate) fn update_progress_drag(&mut self, position: gpui::Point<Pixels>) {
        if !matches!(
            self.progress_interaction,
            ProgressInteractionState::Dragging { .. }
        ) {
            return;
        }

        if let Some(ratio) = self.progress_ratio_for_position(position) {
            self.progress_interaction = ProgressInteractionState::Dragging { ratio };
        }
    }

    pub(crate) fn finish_progress_drag(&mut self, position: gpui::Point<Pixels>) {
        let ProgressInteractionState::Dragging { .. } = self.progress_interaction else {
            return;
        };

        let ratio = self.progress_ratio_for_position(position).or_else(|| {
            match self.progress_interaction {
                ProgressInteractionState::Dragging { ratio } => Some(ratio),
                ProgressInteractionState::Idle => None,
            }
        });

        self.progress_interaction = ProgressInteractionState::Idle;

        let Some(ratio) = ratio else {
            return;
        };

        let Some(duration_ms) = self
            .player_view
            .as_ref()
            .and_then(|player| player.duration_ms)
        else {
            return;
        };

        let target_position_ms = ((duration_ms as f32) * ratio.clamp(0.0, 1.0)).round() as u64;
        self.seek_to(target_position_ms);
    }

    pub(crate) fn current_track_title(&self) -> Option<SharedString> {
        self.player_view
            .as_ref()
            .filter(|player| !player.title.is_empty())
            .map(|player| SharedString::from(player.title.clone()))
    }

    pub(crate) fn current_track_artist(&self) -> Option<SharedString> {
        self.player_view
            .as_ref()
            .filter(|player| !player.artist.is_empty())
            .map(|player| SharedString::from(player.artist.clone()))
    }

    pub(crate) fn current_track_album(&self) -> Option<SharedString> {
        self.player_view
            .as_ref()
            .and_then(|player| player.album.as_ref())
            .filter(|album| !album.is_empty())
            .map(|album| SharedString::from(album.clone()))
    }

    pub(crate) fn library_group_by(&self) -> CatalogGroupSort {
        match &self.catalog_view {
            CatalogViewModel::Tracks(tracks) => CatalogGroupSort::Track(tracks.sort),
            CatalogViewModel::Albums(albums) => CatalogGroupSort::Album(albums.sort),
            CatalogViewModel::Album(_) => CatalogGroupSort::Album(DEFAULT_ALBUM_SORT),
            CatalogViewModel::Artists(_) | CatalogViewModel::Artist(_) => CatalogGroupSort::Artist,
        }
    }

    pub(crate) fn set_catalog_query(
        &mut self,
        group_and_sort_by: CatalogGroupSort,
        requested_range: Range<usize>,
    ) {
        self.dispatch(AppCommand::SetCatalogQuery(CatalogQuery {
            group_and_sort_by,
            filter: self.tag_filter(),
            requested_range,
        }));
    }

    pub(crate) fn show_album(&mut self, album_id: tape_core::AlbumId) {
        self.dispatch(AppCommand::SetCatalogQuery(CatalogQuery {
            group_and_sort_by: self.library_group_by(),
            filter: CatalogFilter::Album(album_id),
            requested_range: 0..200,
        }));
    }

    pub(crate) fn show_artist(&mut self, artist_id: tape_core::ArtistId) {
        self.dispatch(AppCommand::SetCatalogQuery(CatalogQuery {
            group_and_sort_by: CatalogGroupSort::Artist,
            filter: CatalogFilter::Artist(artist_id),
            requested_range: 0..200,
        }));
    }

    pub(crate) fn tag_filter(&self) -> CatalogFilter {
        CatalogFilter::Tags(
            self.tags_view
                .selected_tags
                .as_ref()
                .map(|tags| tags.iter().cloned().collect()),
        )
    }

    pub(crate) fn set_tag_filter(
        &mut self,
        selected_tags: Option<std::collections::HashSet<tape_core::TagId>>,
    ) {
        // The selection is owned by the core and comes back through
        // `tags_view.selected_tags` with the filtered catalog. Mirror it
        // optimistically so a quick second click builds on this one.
        self.tags_view.selected_tags = selected_tags
            .as_ref()
            .map(|tags| tags.iter().cloned().collect());
        self.dispatch(AppCommand::SetTagFilter {
            tag_ids: selected_tags.map(|tags| tags.into_iter().collect()),
        });
    }

    pub(crate) fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Escape closes the menus.
        if event.keystroke.key.as_str() == "escape"
            && (self.track_context_menu.is_some()
                || self.track_tag_menu.is_some()
                || self.tag_context_menu.is_some())
        {
            self.track_context_menu = None;
            self.track_tag_menu = None;
            self.tag_context_menu = None;
            cx.stop_propagation();
            cx.notify();
            return;
        }

        // Destructive: Escape cancels, nothing confirms from the keyboard.
        // Other keys are swallowed so that Space does not toggle playback.
        // The downloads' modals likewise.
        if self.removal_modal.is_some() || self.no_space.is_some() || self.is_downloads_modal_open {
            if event.keystroke.key.as_str() == "escape" {
                self.removal_modal = None;
                self.no_space = None;
                self.close_downloads_modal();
                cx.notify();
            }
            cx.stop_propagation();
            return;
        }

        // Escape clears the track selection.
        if event.keystroke.key.as_str() == "escape" && !self.selected_tracks.is_empty() {
            self.selected_tracks.clear();
            self.selection_anchor = None;
            cx.stop_propagation();
            cx.notify();
            return;
        }

        // TODO(ui-maint): replace this manual text editing with a proper GPUI text input once
        // we need selection, IME, clipboard and richer search interactions.
        if self.is_settings_modal_open || self.is_library_info_modal_open {
            if event.keystroke.key.as_str() == "escape" {
                self.close_settings_modal();
                self.close_library_info_modal();
                cx.stop_propagation();
                cx.notify();
            }
            return;
        }

        if self.new_tag_modal.is_some() {
            let key = event.keystroke.key.as_str();
            match key {
                "escape" => {
                    self.close_new_tag_modal();
                    cx.stop_propagation();
                    cx.notify();
                }
                "enter" => {
                    self.apply_new_tag();
                    cx.stop_propagation();
                    cx.notify();
                }
                "backspace" => {
                    self.new_tag_draft.pop();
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
                                self.new_tag_draft.push_str(text);
                                cx.stop_propagation();
                                cx.notify();
                            }
                        }
                    }
                }
            }
            return;
        }

        if self.library_setup_modal.is_some() {
            let consumed = match self.library_setup_modal {
                Some(LibrarySetupModal::CreateLibrary) => {
                    self.handle_create_library_key_down(event)
                }
                Some(LibrarySetupModal::JoinLibrary) => self.handle_join_library_key_down(event),
                Some(LibrarySetupModal::ImportMusic) => {
                    if event.keystroke.key.as_str() == "escape" {
                        self.close_library_setup_modal();
                        true
                    } else {
                        false
                    }
                }
                None => false,
            };

            if consumed {
                cx.stop_propagation();
                cx.notify();
            }
            return;
        }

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
                // While the answer to the text typed last is on its way, the
                // rows shown are those of an older text: Enter waits for it
                // rather than open what the user did not search for.
                let answered = self.search_results.query == self.search_draft;
                if let Some(row) = self.search_selected.filter(|_| answered) {
                    self.activate_search_row(row);
                }
                cx.stop_propagation();
                cx.notify();
            }
            "up" | "down" => {
                self.move_search_selection(key == "down");
                cx.stop_propagation();
                cx.notify();
            }
            "backspace" => {
                if self.search_draft.pop().is_some() {
                    self.search_draft_changed();
                }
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
                            self.search_draft_changed();
                            cx.stop_propagation();
                            cx.notify();
                        }
                    }
                }
            }
        }
    }

    pub(crate) fn toggle_filters_action(
        &mut self,
        _: &ToggleFilters,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.app_mode != TapeMode::App {
            return;
        }
        self.is_filter_panel_open = !self.is_filter_panel_open;
        cx.notify();
    }

    pub(crate) fn toggle_tracklist_action(
        &mut self,
        _: &ToggleTracklist,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.app_mode != TapeMode::App {
            return;
        }
        self.toggle_tracklist_panel();
        cx.notify();
    }

    pub(crate) fn open_search_action(
        &mut self,
        _: &OpenSearch,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.app_mode != TapeMode::App {
            return;
        }
        self.open_search_modal();
        cx.notify();
    }

    pub(crate) fn clear_search_action(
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

    pub(crate) fn toggle_playback_action(
        &mut self,
        _: &TogglePlayback,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.app_mode != TapeMode::App {
            return;
        }
        self.toggle_playback();
        cx.notify();
    }

    pub(crate) fn handle_global_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !matches!(
            self.progress_interaction,
            ProgressInteractionState::Dragging { .. }
        ) || !event.dragging()
        {
            return;
        }

        self.update_progress_drag(event.position);
        cx.notify();
    }

    pub(crate) fn handle_global_mouse_up(
        &mut self,
        event: &MouseUpEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.button != MouseButton::Left {
            return;
        }

        if matches!(
            self.progress_interaction,
            ProgressInteractionState::Dragging { .. }
        ) {
            self.finish_progress_drag(event.position);
            cx.notify();
        }
    }
}

fn prepend_track_sort(attribute: TrackSortAttribute, sort: TrackSortSpec) -> TrackSortSpec {
    [attribute, sort[0], sort[1], sort[2]]
}

impl Focusable for TapeRoot {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

/// Handlers for gpui's frame-time overlay actions (F12 / Shift-F12).
#[cfg(feature = "frame-overlay")]
fn frame_overlay_actions<E: InteractiveElement>(element: E, cx: &mut Context<TapeRoot>) -> E {
    element
        .on_action(cx.listener(
            |_: &mut TapeRoot, _: &crate::ToggleFrameOverlay, window, _| {
                window.cycle_debug_frame_overlay_mode();
            },
        ))
        .on_action(cx.listener(
            |_: &mut TapeRoot, _: &crate::ResetFrameOverlayStats, window, _| {
                window.reset_debug_frame_overlay_stats();
            },
        ))
}

#[cfg(not(feature = "frame-overlay"))]
fn frame_overlay_actions<E: InteractiveElement>(element: E, _: &mut Context<TapeRoot>) -> E {
    element
}

impl Render for TapeRoot {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let frame_start = Instant::now();
        // TODO(ui-maint): the root view still mixes command dispatch, transient UI state and
        // service-backed state. Push more of this into `tape-app` as view models/commands.
        let t = theme();
        let decorations = window.window_decorations();
        let rounding = px(8.);

        // The outermost element is a transparent backdrop that provides an
        // invisible resize border around the visible window. When using
        // client-side decorations we call `set_client_inset` so the compositor
        // knows the visible content is inset from the actual window edges.
        // A full-window hitbox detects mouse position near the edges and sets
        // the appropriate resize cursor, while mouse-down in that zone starts
        // the platform resize operation.
        //
        // When the window is tiled/maximised the inset collapses to zero on
        // the tiled sides so there is no dead space against screen edges.
        let backdrop = div()
            .id("window-backdrop")
            .size_full()
            .bg(transparent_black())
            .flex()
            .map(|d| match decorations {
                gpui::Decorations::Server => d,
                gpui::Decorations::Client { tiling } => {
                    window.set_client_inset(px(RESIZE_BORDER_PX));
                    d.child(
                        canvas(
                            |_bounds, window, _| {
                                window.insert_hitbox(
                                    Bounds::new(
                                        point(px(0.0), px(0.0)),
                                        window.window_bounds().get_bounds().size,
                                    ),
                                    HitboxBehavior::Normal,
                                )
                            },
                            move |_bounds, hitbox, window, _| {
                                let mouse = window.mouse_position();
                                let size = window.window_bounds().get_bounds().size;
                                let Some(edge) =
                                    resize_edge(mouse, px(RESIZE_BORDER_PX), size, tiling)
                                else {
                                    return;
                                };
                                window.set_cursor_style(
                                    match edge {
                                        ResizeEdge::Top | ResizeEdge::Bottom => {
                                            CursorStyle::ResizeUpDown
                                        }
                                        ResizeEdge::Left | ResizeEdge::Right => {
                                            CursorStyle::ResizeLeftRight
                                        }
                                        ResizeEdge::TopLeft | ResizeEdge::BottomRight => {
                                            CursorStyle::ResizeUpLeftDownRight
                                        }
                                        ResizeEdge::TopRight | ResizeEdge::BottomLeft => {
                                            CursorStyle::ResizeUpRightDownLeft
                                        }
                                    },
                                    &hitbox,
                                );
                            },
                        )
                        .size_full()
                        .absolute(),
                    )
                    .when(!tiling.top, |d| d.pt(px(RESIZE_BORDER_PX)))
                    .when(!tiling.bottom, |d| d.pb(px(RESIZE_BORDER_PX)))
                    .when(!tiling.left, |d| d.pl(px(RESIZE_BORDER_PX)))
                    .when(!tiling.right, |d| d.pr(px(RESIZE_BORDER_PX)))
                    .when(!(tiling.top || tiling.left), |d| d.rounded_tl(rounding))
                    .when(!(tiling.top || tiling.right), |d| d.rounded_tr(rounding))
                    .when(!(tiling.bottom || tiling.left), |d| d.rounded_bl(rounding))
                    .when(!(tiling.bottom || tiling.right), |d| d.rounded_br(rounding))
                    .on_mouse_down(MouseButton::Left, move |e, window, _| {
                        let size = window.window_bounds().get_bounds().size;
                        if let Some(edge) =
                            resize_edge(e.position, px(RESIZE_BORDER_PX), size, tiling)
                        {
                            window.start_window_resize(edge);
                        }
                    })
                }
            });

        // The inner content div holds the actual visible window. It gets its
        // own rounding + overflow_hidden so child elements are clipped to the
        // rounded shape. The on_mouse_move stops propagation so that the
        // backdrop's resize cursor doesn't bleed into the content area.
        let content = div()
            .id("tape-root")
            .on_mouse_move(|_e, _, cx| cx.stop_propagation())
            .cursor(CursorStyle::Arrow)
            .map(|d| match decorations {
                gpui::Decorations::Server => d,
                gpui::Decorations::Client { tiling } => d
                    .when(!(tiling.top || tiling.left), |d| d.rounded_tl(rounding))
                    .when(!(tiling.top || tiling.right), |d| d.rounded_tr(rounding))
                    .when(!(tiling.bottom || tiling.left), |d| d.rounded_bl(rounding))
                    .when(!(tiling.bottom || tiling.right), |d| d.rounded_br(rounding)),
            })
            .overflow_hidden()
            .key_context(
                if self.is_search_modal_open
                    || self.library_setup_modal.is_some()
                    || self.new_tag_modal.is_some()
                    || self.removal_modal.is_some()
                    || self.no_space.is_some()
                    || self.is_downloads_modal_open
                {
                    "TapeSearch"
                } else if self.is_settings_modal_open || self.is_library_info_modal_open {
                    "TapeSearch"
                } else {
                    "Tape"
                },
            )
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(Self::toggle_filters_action))
            .on_action(cx.listener(Self::toggle_tracklist_action))
            .on_action(cx.listener(Self::open_search_action))
            .on_action(cx.listener(Self::toggle_playback_action))
            .on_action(cx.listener(Self::clear_search_action))
            .on_action(cx.listener(|this, _: &OpenSettings, _, cx| {
                this.open_settings_modal();
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ImportMusic, _, cx| {
                // As the header's import button: a device that can import,
                // into an open library.
                if this.app_mode == TapeMode::App && this.status_view.can_import {
                    this.open_library_setup_modal(LibrarySetupModal::ImportMusic);
                    cx.notify();
                }
            }))
            .on_action(|_: &Minimize, window, _| window.minimize_window())
            .on_action(|_: &Zoom, window, _| window.zoom_window())
            .map(|this| frame_overlay_actions(this, cx))
            .on_key_down(cx.listener(Self::handle_key_down))
            .on_mouse_move(cx.listener(Self::handle_global_mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::handle_global_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::handle_global_mouse_up))
            .size_full()
            .bg(t.bg_base)
            .text_color(t.text_primary)
            .relative()
            .child(
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .child(self.render_window_header(window, cx))
                    .when(
                        self.app_mode == TapeMode::App && self.player_view.is_some(),
                        |this| this.child(self.render_top_panel(cx)),
                    )
                    .when(self.app_mode != TapeMode::App, |this| {
                        this.child(
                            div()
                                .flex_1()
                                .overflow_hidden()
                                .p_3()
                                .flex()
                                .flex_col()
                                .when_some(
                                    self.local_error
                                        .clone()
                                        .or_else(|| self.status_view.last_error.clone()),
                                    |this, error| {
                                        this.child(
                                            div().text_sm().text_color(t.text_error).child(error),
                                        )
                                    },
                                )
                                .child(self.render_empty_library(cx)),
                        )
                    })
                    .when(self.app_mode == TapeMode::App, |this| {
                        this.child(
                            div()
                                .flex_1()
                                .flex_basis(relative(0.))
                                .overflow_hidden()
                                .flex()
                                .when(self.is_filter_panel_open, |this| {
                                    this.child(self.render_filter_panel(cx))
                                })
                                .child(
                                    div()
                                        .flex_1()
                                        .flex_basis(relative(0.))
                                        .flex()
                                        .overflow_hidden()
                                        .child(
                                            div()
                                                .flex_1()
                                                .flex_basis(relative(0.))
                                                .overflow_hidden()
                                                .flex()
                                                .flex_col()
                                                .children(self.render_content_header())
                                                .when_some(
                                                    self.local_error.clone().or_else(|| {
                                                        self.status_view.last_error.clone()
                                                    }),
                                                    |this, error| {
                                                        this.child(
                                                            div()
                                                                .px_3()
                                                                .py_2()
                                                                .text_sm()
                                                                .text_color(t.text_error)
                                                                .child(error),
                                                        )
                                                    },
                                                )
                                                .child(match &self.catalog_view {
                                                    _ if self.is_library_empty() => {
                                                        self.render_empty_library(cx)
                                                    }
                                                    CatalogViewModel::Album(_) => {
                                                        self.render_album_detail(cx)
                                                    }
                                                    CatalogViewModel::Albums(_) => {
                                                        self.render_album_grid(cx)
                                                    }
                                                    CatalogViewModel::Tracks(_) => {
                                                        self.render_track_list(cx)
                                                    }
                                                    CatalogViewModel::Artist(_) => {
                                                        self.render_artist_detail(cx)
                                                    }
                                                    CatalogViewModel::Artists(_) => {
                                                        self.render_artist_list(cx)
                                                    }
                                                }),
                                        )
                                        .when(self.is_tracklist_panel_open, |this| {
                                            this.child(self.render_tracklist_panel(cx))
                                        }),
                                ),
                        )
                    }),
            )
            .child(self.render_search_modal(cx))
            .child(self.render_track_tag_menu_overlay(cx))
            .child(self.render_track_context_menu_overlay(cx))
            .child(self.render_tag_context_menu_overlay(cx))
            .child(self.render_library_setup_modal(cx))
            .child(self.render_settings_modal(cx))
            .child(self.render_library_info_modal(cx))
            .child(self.render_new_tag_modal(cx))
            .child(self.render_downloads_modal(cx))
            .child(self.render_removal_modal(cx))
            .child(self.render_no_space_modal(cx));

        let frame_elapsed = frame_start.elapsed();
        if frame_elapsed.as_millis() > 2 {
            eprintln!(
                "[perf] TapeRoot::render total: {:.2}ms",
                frame_elapsed.as_secs_f64() * 1000.0
            );
        }

        backdrop.child(content)
    }
}
