use std::path::PathBuf;
use std::time::Instant;

use gpui::prelude::*;
use gpui::{
    App, Bounds, Context, CursorStyle, FocusHandle, Focusable, HitboxBehavior, MouseButton, Pixels,
    Render, ResizeEdge, ScrollHandle, Task, Tiling, UniformListScrollHandle, Window, canvas, div,
    point, px, relative, transparent_black,
};
use tape_app::{
    AppCommand, AppError, CatalogViewModel, CommandSender, DownloadPlan, DownloadsViewModel,
    LibraryInfoViewModel, PlayerViewModel, RemovalPlan, SearchPaletteViewModel, SetupCommand,
    StateView, StatusViewModel, TagViewModel, TagsViewModel, TapeApp, TapeMode, TrackTagsViewModel,
    TracklistViewModel,
};

use crate::components::library_care::LibraryCare;
use crate::components::metadata_editor::{EditorOrigin, MetadataEditor};
pub(crate) use crate::components::removal_modal::RemovalModal;
use tape_core::TrackId;

use crate::components::scrollbar::{ScrollbarDrag, new_scrollbar_drag};

use crate::theme::theme;
use crate::{EditMetadata, ImportMusic, Minimize, OpenSettings, Zoom};

pub(crate) mod catalog;
mod commands;
mod input;
mod progress;
mod search;
mod subscriptions;
pub(crate) mod tags;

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
    pub(crate) listening_stats_view: tape_app::ListeningStatsViewModel,
    pub(crate) stats_period: tape_app::StatsPeriod,
    pub(crate) library_section: usize,
    pub(crate) downloads_view: DownloadsViewModel,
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
    /// The library export: running, or what came of the last one.
    pub(crate) export: Option<crate::components::library_export::Export>,
    pub(crate) library_setup_modal: Option<LibrarySetupModal>,
    pub(crate) new_tag_modal: Option<NewTagContext>,
    pub(crate) tag_header: Option<crate::root::tags::TagHeader>,
    pub(crate) removal_modal: Option<RemovalModal>,
    pub(crate) metadata_editor: Option<MetadataEditor>,
    pub(crate) library_care: Option<LibraryCare>,
    /// Bumped by every opening of the editor, Library care or a cover
    /// search, and by a session change: an async answer counts only if its
    /// generation is still shown.
    pub(crate) ui_generation: u64,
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
    /// The rows of the track listing last asked for while scrolling: not
    /// asked again while the visible rows are in them. Forgotten when what is
    /// listed can change (listing, sort, filter, page), when a catalog view
    /// arrives, and when the library changes.
    pub(crate) requested_track_rows: Option<std::ops::Range<usize>>,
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
    Preview {
        path: PathBuf,
        audio_files: usize,
        playlists: usize,
        problems: usize,
    },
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
    DownloadsViewModel,
) {
    match state {
        StateView::Loading => (
            TapeMode::Loading,
            None,
            CatalogViewModel::default(),
            TracklistViewModel::default(),
            TagsViewModel::default(),
            StatusViewModel::default(),
            LibraryInfoViewModel::default(),
            DownloadsViewModel::default(),
        ),
        StateView::Error(error) => (
            TapeMode::Error,
            None,
            CatalogViewModel::default(),
            TracklistViewModel::default(),
            TagsViewModel::default(),
            StatusViewModel {
                last_error: Some(AppError::Failed(error.clone())),
                ..StatusViewModel::default()
            },
            LibraryInfoViewModel::default(),
            DownloadsViewModel::default(),
        ),
        StateView::Setup(setup) => (
            TapeMode::Setup,
            None,
            CatalogViewModel::default(),
            TracklistViewModel::default(),
            TagsViewModel::default(),
            setup.views.status.view.clone(),
            LibraryInfoViewModel::default(),
            DownloadsViewModel::default(),
        ),
        StateView::App(app) => (
            TapeMode::App,
            app.views.player.view.clone(),
            app.views.catalog.view.clone(),
            app.views.tracklist.view.clone(),
            app.views.tags.view.clone(),
            app.views.status.view.clone(),
            app.views.library_info.view.clone(),
            app.views.downloads.view.clone(),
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
        StateView::Loading => (None, None),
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
            downloads_view,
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
            downloads_view,
            search_draft: String::new(),
            listening_stats_view: Default::default(),
            stats_period: Default::default(),
            library_section: 0,
            is_search_modal_open: false,
            search_results: SearchPaletteViewModel::default(),
            search_expanded: [false; 3],
            search_selected: None,
            search_scroll: ScrollHandle::new(),
            is_settings_modal_open: false,
            is_library_info_modal_open: false,
            leave_armed_at: None,
            is_leaving_library: false,
            export: None,
            library_setup_modal: None,
            new_tag_modal: None,
            tag_header: None,
            removal_modal: None,
            metadata_editor: None,
            library_care: None,
            ui_generation: 0,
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
            requested_track_rows: None,
            tracklist_scroll_handle: UniformListScrollHandle::default(),
            scrollbar_drag: new_scrollbar_drag(),
            tracklist_scrollbar_drag: new_scrollbar_drag(),
            session_tasks: Vec::new(),
        };

        this.spawn_state_subscriptions(state, cx);
        Self::spawn_session_watch(sessions, cx);

        this
    }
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
        self.sync_tag_header(window, cx);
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
            .font_family(crate::assets::FONT_FAMILY)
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
                    || self.tracklist_view.replacement.is_some()
                    || self.no_space.is_some()
                    || self.is_downloads_modal_open
                    || self.is_settings_modal_open
                    || self.is_library_info_modal_open
                    || self.metadata_editor.is_some()
                    || self.library_care.is_some()
                {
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
            .on_action(cx.listener(|this, _: &EditMetadata, window, cx| {
                // The selection of the track list, if any.
                if this.app_mode == TapeMode::App && !this.selected_tracks.is_empty() {
                    let tracks = this.selected_tracks.clone();
                    this.open_metadata_editor(tracks, EditorOrigin::Library, window, cx);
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
                                    self.local_error.clone().or_else(|| {
                                        self.status_view
                                            .last_error
                                            .as_ref()
                                            .map(ToString::to_string)
                                    }),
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
                                                .children(self.render_content_header(window, cx))
                                                .when_some(
                                                    self.local_error.clone().or_else(|| {
                                                        self.status_view
                                                            .last_error
                                                            .as_ref()
                                                            .map(ToString::to_string)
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
            .child(self.render_library_care(cx))
            // Last: it can sit over Library care.
            .child(self.render_metadata_editor(cx))
            .child(self.render_no_space_modal(cx))
            .child(self.render_playback_confirmation(cx));

        let frame_elapsed = frame_start.elapsed();
        if frame_elapsed.as_millis() > 2 {
            log::trace!(
                "TapeRoot::render total: {:.2}ms",
                frame_elapsed.as_secs_f64() * 1000.0
            );
        }

        backdrop.child(content)
    }
}
