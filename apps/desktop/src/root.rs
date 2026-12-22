//! The desktop view and its overlay stack, including focus-scoped reading text.

use std::cell::Cell;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use gpui::prelude::*;
use gpui::{
    App, Bounds, Context, CursorStyle, ExternalPaths, FocusHandle, Focusable, HitboxBehavior,
    MouseButton, NavigationDirection, Pixels, Render, ResizeEdge, Subscription, Task, Tiling,
    UniformListScrollHandle, Window, canvas, div, point, px, relative, transparent_black,
};
use tape_app::{
    AppCommand, CatalogViewModel, CollectionFiles, CommandSender, DeviceSettings, DownloadPlan,
    DownloadsViewModel, JoiningViewModel, LibraryInfoViewModel, OnboardingCommand, Page,
    PlayerViewModel, RemovalPlan, RequestType, SearchPaletteViewModel, StatusViewModel,
    TagViewModel, TagsViewModel, TapeApp, TapeMode, TrackTagsViewModel, TracklistViewModel,
};

use crate::components::metadata_editor::EditorOrigin;
use crate::components::side_panel::SidePanel;
use tape_core::{AlbumId, ArtistLink, TrackId};

use crate::components::rail::Rails;
use crate::components::scrollbar::ScrollbarState;
use crate::components::ui::{WindowCorners, v_flex};

use crate::theme::theme;
use crate::{EditMetadata, ImportMusic, Minimize, OpenSettings, ReceiveMusic, ReportProblem, Zoom};

pub(crate) mod catalog;
mod commands;
mod input;
pub(crate) mod overlays;
mod progress;
pub(crate) mod scroll;
mod search;
mod selection;
mod subscriptions;
pub(crate) mod surfaces;
pub(crate) mod tags;

pub(crate) use overlays::Overlay;
pub(crate) use selection::{Collections, Selection, count_text};
pub(crate) use surfaces::{Surface, Surfaces};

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
    pub(crate) onboarding_commands: Option<CommandSender<OnboardingCommand>>,
    /// Joining a library, in onboarding: pairing, then the first sync.
    pub(crate) joining: JoiningViewModel,
    /// The screen of the onboarding flow shown while a library syncs.
    pub(crate) onboarding_step: crate::components::onboarding::OnboardingStep,
    pub(crate) focus_handle: FocusHandle,
    pub(crate) player_view: Option<PlayerViewModel>,
    pub(crate) remote: tape_app::RemoteStatus,
    pub(crate) catalog_view: CatalogViewModel,
    pub(crate) tracklist_view: TracklistViewModel,
    pub(crate) search_palette_view: SearchPaletteViewModel,
    pub(crate) tags_view: TagsViewModel,
    pending_request: Option<RequestType>,
    pending_local_only: Option<bool>,
    /// The tags of the track a tag menu shows: valid for it only when the
    /// `track_id` is the menu's.
    pub(crate) track_tags: TrackTagsViewModel,
    pub(crate) status_view: StatusViewModel,
    pub(crate) settings: DeviceSettings,
    pub(crate) files_dir: crate::files_dir::FilesDirConfig,
    /// Where this device plays; chosen in the player bar.
    pub(crate) outputs: tape_player::desktop::OutputSelection,
    /// The AirPlay speakers on the network; `None` if discovery could not start.
    pub(crate) speakers: Option<tape_player::desktop::AirPlaySpeakers>,
    pub(crate) files_dir_error: Option<String>,
    pub(crate) library_info_view: LibraryInfoViewModel,
    pub(crate) listening_stats_view: tape_app::ListeningStatsViewModel,
    pub(crate) stats_range: tape_app::StatsRange,
    pub(crate) ranking_view: tape_app::RankingViewModel,
    /// The Ranking section's list: only its visible rows are drawn.
    pub(crate) ranking_list: gpui::ListState,
    /// Where the pointer is over a duel track's waveform.
    pub(crate) duel_pointer: Option<crate::components::ranking::DuelPointer>,
    /// The scroll position of the Settings or Listening page shown.
    pub(crate) page_scroll: crate::components::sidebar_modal::PageScroll,
    pub(crate) downloads_view: DownloadsViewModel,
    /// The modals and menus shown over the window, bottom to top.
    pub(crate) overlays: Vec<Overlay>,
    /// When "Leave library" was first clicked: a second click counts only
    /// after a short delay, and the warning shows until then.
    pub(crate) leave_armed_at: Option<std::time::Instant>,
    /// Leaving was dispatched; the last sync can take a few seconds.
    pub(crate) is_leaving_library: bool,
    /// The library export: running, or what came of the last one.
    pub(crate) export: Option<crate::components::library_export::Export>,
    pub(crate) tag_header: Option<crate::root::tags::TagHeader>,
    /// The visible tag header's fold state.
    pub(crate) tag_header_fold: Cell<Option<crate::components::content::HeaderFold>>,
    /// The open tag header's last measured height.
    pub(crate) tag_header_open_height: Cell<f32>,
    /// Bumped by every opening of the editor, Library care or a cover
    /// search, and by a session change: an async answer counts only if its
    /// generation is still shown.
    pub(crate) ui_generation: u64,
    /// Bumped by every overlay opened and every Escape: an editor asked
    /// for albums or artists opens only if it is still the last thing
    /// asked (`edit_collections`).
    pub(crate) last_request: u64,
    /// The tracks, albums or artists selected in the rows shown;
    /// `root/selection.rs`.
    pub(crate) selection: selection::Selection,
    pub(crate) is_filter_panel_open: bool,
    pub(crate) is_library_section_collapsed: bool,
    pub(crate) is_tags_section_collapsed: bool,
    pub(crate) is_tracklist_panel_open: bool,
    pub(crate) side_panel: SidePanel,

    pub(crate) import_state: ImportState,

    pub(crate) progress_interaction: ProgressInteractionState,
    pub(crate) progress_bar_bounds: Option<Bounds<Pixels>>,
    /// The pointer is over the progress bar, which then grows.
    pub(crate) progress_hovered: bool,
    /// The sidebar's width as last dragged, ahead of the saved setting.
    pub(crate) sidebar_width: Option<Pixels>,
    /// While its edge is dragged: the pointer's x and the width at the press.
    pub(crate) sidebar_resize: Option<(Pixels, Pixels)>,
    /// Sidebar navigation target pressed on mouse-down, matched on mouse-up
    /// without GPUI's `.on_click` `window.refresh()` cache invalidation.
    pub(crate) pressed_sidebar_request: Option<RequestType>,
    /// A command that could not be sent; the toast shows it until closed.
    pub(crate) local_error: Option<String>,
    /// The latest error or warning shown in the corner.
    pub(crate) toast: Option<crate::components::toast::Toast>,
    /// Toasts shown so far: each one's id.
    pub(crate) toasts_shown: u64,
    pub(crate) scroll: scroll::ListingScroll,
    /// The rows of the listing last asked for while scrolling, until they
    /// arrive: not asked again while the visible rows are in them. Forgotten
    /// when the listing changes, when the library changes, and after
    /// `PendingRows::PATIENCE`.
    pub(crate) requested_rows: Option<crate::components::track_list::PendingRows>,
    /// Debounced row request while scrubbing the rail: fires once the visible
    /// range stays still long enough to mean the user paused on a tick.
    pub(crate) scrub_settle: Option<crate::components::track_list::ScrubSettle>,
    /// How fast the listing shown scrolls, to ask for the rows it reaches
    /// before it reaches them.
    pub(crate) row_motion: crate::components::track_list::ScrollMotion,
    /// How long the app takes to answer a window of rows, per listing.
    pub(crate) row_load_times: crate::components::track_list::LoadTimes,
    pub(crate) tracklist_scroll_handle: UniformListScrollHandle,
    /// Last tracklist page start requested while infinite-scrolling; cleared when a new page arrives.
    pub(crate) requested_tracklist_page: Option<Option<usize>>,
    /// The app sends the tracklist's rows around the current track (the
    /// last page asked for was `None`), not a page scrolled to.
    pub(crate) tracklist_follows_head: bool,
    /// The current row is on screen in the tracklist panel, as last drawn:
    /// if not, the panel's header offers Current.
    pub(crate) tracklist_shows_current: bool,
    pub(crate) rails: Rails,
    /// The scrollbar of the playback queue.
    pub(crate) tracklist_scrollbar: ScrollbarState,
    /// Pointer-tracked drag-and-drop state of the tracklist panel.
    pub(crate) tracklist_drag: crate::components::tracklist_panel::TracklistDragState,
    /// Subscriptions bound to the current core session; replaced (and thereby
    /// cancelled) on every session change.
    session_tasks: Vec<Task<()>>,
    /// Release update status, checked once at startup and on demand in Settings.
    /// The telemetry pings have started: once per launch.
    telemetry_sent: bool,
    /// Settings' "Show what is sent", while open.
    pub(crate) telemetry_preview: Option<crate::components::settings_modal::TelemetryPreview>,
    pub(crate) update_state: crate::updater::UpdateState,
    /// Running update check or download/install task.
    update_task: Option<Task<()>>,
    /// What to do with a verified update when the application closes.
    restart_target: Arc<Mutex<Option<crate::updater::RestartPlan>>>,
    /// The cached views of the window's regions; `root/surfaces.rs`.
    pub(crate) surfaces: Surfaces,
    /// Draws every surface again when the root is notified.
    _refresh_surfaces: Subscription,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LibraryOnboardingModal {
    CreateLibrary,
    JoinLibrary,
    ImportMusic,
}

/// What the tag picker acts on.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum TagTarget {
    /// The tags of one track: a click toggles one.
    Track(TrackId),
    /// A click adds these tracks to a tag.
    Tracks(Vec<TrackId>),
    /// A click adds the tracks of these albums or artists to a tag.
    Collections(Collections),
}

/// The menu that lists the tags for `target`.
#[derive(Debug, Clone)]
pub(crate) struct TagPicker {
    pub(crate) target: TagTarget,
    pub(crate) position: gpui::Point<Pixels>,
}

/// The context menu of a track row (right-click).
#[derive(Debug, Clone)]
pub(crate) struct TrackContextMenuContext {
    pub(crate) track_id: TrackId,
    pub(crate) row_page: Option<Page>,
    pub(crate) album_id: Option<AlbumId>,
    /// The names the pages opened from the menu are given until they load.
    pub(crate) album_name: String,
    /// The track's artists, one "Go to" entry each.
    pub(crate) artists: Vec<ArtistLink>,
    pub(crate) track_title: String,
    /// What downloading and removing act on: the selection, if the row is
    /// in it, else the track.
    pub(crate) tracks: Vec<TrackId>,
    pub(crate) local: bool,
    /// Whether the selected player can queue this track.
    pub(crate) playable: bool,
    pub(crate) position: gpui::Point<Pixels>,
    /// What downloading and removing `tracks` would do, once counted.
    pub(crate) download: Option<DownloadPlan>,
    pub(crate) removal: Option<RemovalPlan>,
    /// Opened on a tracklist entry: the track is queued already.
    pub(crate) tracklist: Option<TracklistMenuEntry>,
}

/// The tracklist entry a track menu was opened on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct TracklistMenuEntry {
    pub(crate) version: tape_app::TracklistVersion,
    pub(crate) position: usize,
    /// It is not the current entry: it can be removed.
    pub(crate) removable: bool,
}

/// The context menu of an album card or an artist row (right-click): of
/// it, or of the selection it is part of.
#[derive(Debug, Clone)]
pub(crate) struct CollectionContextMenu {
    pub(crate) collections: Collections,
    /// How a title names them: `"Title"`, `3 albums`.
    pub(crate) name: String,
    /// The name of the one album or artist, as it is; none for a selection.
    pub(crate) title: Option<String>,
    /// The files of the one album or artist; none for a selection, whose
    /// rows may not all be loaded.
    pub(crate) files: Option<CollectionFiles>,
    pub(crate) position: gpui::Point<Pixels>,
}

/// The context menu of a tag: a right click in the sidebar, or "More" in its header.
#[derive(Debug, Clone)]
pub(crate) struct TagContextMenu {
    pub(crate) tag: TagViewModel,
    pub(crate) position: gpui::Point<Pixels>,
}

#[derive(Debug, Clone)]
pub(crate) enum ImportState {
    /// Waiting for the user to pick or drop paths.
    Idle,
    /// The system file picker is open.
    PickingPath,
    /// Listing the files of the selected paths, for a preview.
    Scanning { paths: Vec<PathBuf> },
    /// Preview of what will be imported.
    Preview {
        paths: Vec<PathBuf>,
        audio_files: usize,
        playlists: usize,
        tag_images: usize,
        problems: usize,
        /// Audio files that will not be imported, by format: its name and
        /// how many, the most first.
        unsupported: Vec<(&'static str, usize)>,
    },
    /// The import runs, or has ended: the modal shows its progress, then
    /// what came of it. Closing the modal does not stop it.
    Importing { paths: Vec<PathBuf> },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum ProgressInteractionState {
    Idle,
    Dragging {
        version: tape_app::PlayerVersion,
        ratio: f32,
    },
}

impl TapeRoot {
    pub(crate) fn new(
        app_shell: TapeApp,
        files_dir: crate::files_dir::FilesDirConfig,
        outputs: tape_player::desktop::OutputSelection,
        speakers: Option<tape_player::desktop::AirPlaySpeakers>,
        check_updates: bool,
        restart_target: Arc<Mutex<Option<crate::updater::RestartPlan>>>,
        cx: &mut Context<Self>,
    ) -> Self {
        // Subscribe before reading the initial state so no transition is missed.
        let sessions = app_shell.watch_session();
        let state = app_shell.view_state();
        let mut this = Self {
            app_shell,
            app_mode: TapeMode::Loading,
            app_commands: None,
            onboarding_commands: None,
            joining: JoiningViewModel::Idle,
            onboarding_step: Default::default(),
            focus_handle: cx.focus_handle(),
            player_view: None,
            remote: Default::default(),
            catalog_view: Default::default(),
            tracklist_view: Default::default(),
            search_palette_view: Default::default(),
            tags_view: Default::default(),
            pending_request: None,
            pending_local_only: None,
            track_tags: TrackTagsViewModel::default(),
            status_view: Default::default(),
            settings: Default::default(),
            files_dir_error: files_dir.error.clone(),
            files_dir,
            outputs,
            speakers,
            library_info_view: Default::default(),
            downloads_view: Default::default(),
            listening_stats_view: Default::default(),
            stats_range: Default::default(),
            ranking_view: Default::default(),
            ranking_list: gpui::ListState::new(1, gpui::ListAlignment::Top, px(400.)),
            duel_pointer: None,
            page_scroll: Default::default(),
            overlays: Vec::new(),
            leave_armed_at: None,
            is_leaving_library: false,
            export: None,
            tag_header: None,
            tag_header_fold: Cell::new(None),
            tag_header_open_height: Cell::new(0.),
            ui_generation: 0,
            last_request: 0,
            selection: selection::Selection::default(),
            is_filter_panel_open: true,
            is_library_section_collapsed: false,
            is_tags_section_collapsed: false,
            is_tracklist_panel_open: false,
            side_panel: SidePanel::default(),
            import_state: ImportState::Idle,
            progress_interaction: ProgressInteractionState::Idle,
            progress_bar_bounds: None,
            progress_hovered: false,
            sidebar_width: None,
            sidebar_resize: None,
            pressed_sidebar_request: None,
            local_error: None,
            toast: None,
            toasts_shown: 0,
            scroll: Default::default(),
            requested_rows: None,
            scrub_settle: None,
            row_motion: Default::default(),
            row_load_times: Default::default(),
            tracklist_scroll_handle: UniformListScrollHandle::default(),
            requested_tracklist_page: None,
            tracklist_follows_head: true,
            tracklist_shows_current: true,
            rails: Rails::default(),
            tracklist_scrollbar: ScrollbarState::default(),
            tracklist_drag: Default::default(),
            session_tasks: Vec::new(),
            telemetry_sent: false,
            telemetry_preview: None,
            update_state: crate::updater::UpdateState::Idle,
            update_task: None,
            restart_target,
            surfaces: Surfaces::new(cx),
            _refresh_surfaces: cx.observe_self(|this, cx| this.surfaces.notify_all(cx)),
        };

        this.apply_state_snapshot(&state);
        this.spawn_state_subscriptions(state, cx);
        Self::spawn_session_watch(sessions, cx);
        if crate::updater::should_check_on_startup(check_updates) {
            this.check_for_updates(true, cx);
        }

        this
    }

    fn notify_update_state(&mut self, cx: &mut Context<Self>) {
        self.surfaces.notify(Surface::PlayerBar, cx);
        self.surfaces.notify(Surface::Overlay, cx);
        cx.notify();
        cx.refresh_windows();
    }

    /// The telemetry pings ([`crate::telemetry`]), from the first library
    /// this launch opens.
    fn send_telemetry(&mut self, cx: &mut Context<Self>) {
        if self.telemetry_sent || !tape_app::TELEMETRY_ENABLED {
            return;
        }
        self.telemetry_sent = true;
        let app = self.app_shell.clone();
        cx.spawn(async move |_, cx| crate::telemetry::run(app, cx).await)
            .detach();
    }

    pub(crate) fn check_for_updates(&mut self, silent: bool, cx: &mut Context<Self>) {
        use crate::updater::UpdateState;

        if matches!(
            self.update_state,
            UpdateState::Checking | UpdateState::Installing(_) | UpdateState::ReadyToRestart { .. }
        ) {
            return;
        }
        self.update_state = UpdateState::Checking;
        self.notify_update_state(cx);

        let task = cx.spawn(async move |this, cx| {
            let result = crate::http::run_on_thread(crate::updater::check_for_update).await;
            let _ = this.update(cx, |this, cx| {
                this.update_task = None;
                match result {
                    Ok(Some(release)) => {
                        let auto_install = silent && crate::updater::can_install_release(&release);
                        this.update_state = UpdateState::Available(release);
                        if auto_install {
                            this.install_available_update(true, cx);
                            return;
                        }
                    }
                    Ok(None) => {
                        this.update_state = if silent {
                            UpdateState::Idle
                        } else {
                            UpdateState::UpToDate
                        };
                    }
                    Err(message) => {
                        if silent {
                            log::debug!("startup update check failed: {message}");
                            this.update_state = UpdateState::Idle;
                        } else {
                            this.update_state = UpdateState::Failed {
                                release: None,
                                message,
                            };
                        }
                    }
                }
                this.notify_update_state(cx);
            });
        });
        self.update_task = Some(task);
    }

    pub(crate) fn install_available_update(&mut self, silent: bool, cx: &mut Context<Self>) {
        use crate::updater::UpdateState;

        let release = match &self.update_state {
            UpdateState::Available(release) => release.clone(),
            UpdateState::Failed {
                release: Some(release),
                ..
            } => release.clone(),
            _ => return,
        };

        if !crate::updater::can_install_release(&release) {
            cx.open_url(&release.release_url);
            return;
        }

        self.update_state = UpdateState::Installing(release.clone());
        self.notify_update_state(cx);

        let release_for_bg = release.clone();
        let task = cx.spawn(async move |this, cx| {
            let result =
                crate::http::run_on_thread(move || crate::updater::install_update(release_for_bg))
                    .await;
            let _ = this.update(cx, |this, cx| {
                this.update_task = None;
                match result {
                    Ok(installed) => {
                        *this
                            .restart_target
                            .lock()
                            .unwrap_or_else(|error| error.into_inner()) =
                            Some(crate::updater::RestartPlan {
                                target: installed.restart_target,
                                restart: false,
                            });
                        this.update_state = UpdateState::ReadyToRestart { release };
                    }
                    Err(message) => {
                        if silent {
                            log::warn!("background update install failed: {message}");
                        }
                        this.update_state = UpdateState::Failed {
                            release: Some(release),
                            message,
                        };
                    }
                }
                this.notify_update_state(cx);
            });
        });
        self.update_task = Some(task);
    }

    pub(crate) fn restart_for_update(&mut self, cx: &mut Context<Self>) {
        let mut pending = self
            .restart_target
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let Some(plan) = pending.as_mut() else { return };
        plan.restart = true;
        #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
        let crate::updater::RestartTarget::Installed(target) = &plan.target;
        #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
        let target = target.clone();
        drop(pending);

        #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
        {
            let args = std::env::args_os()
                .skip(1)
                .filter(|arg| !arg.to_string_lossy().starts_with("-psn_"))
                .collect();
            cx.set_restart_path(target);
            cx.set_restart_arguments(args);
            cx.restart();
        }
        #[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
        cx.quit();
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
        crate::theme::set_theme(self.settings.theme, window.appearance());
        window.set_rem_size(
            crate::theme::BASE_REM_SIZE * crate::theme::text_scale(self.settings.text_size),
        );
        let t = theme();
        self.sync_tag_header(window, cx);
        let decorations = window.window_decorations();
        WindowCorners::publish(window);
        let corners = WindowCorners::current();
        // Before the surfaces render, which read them.
        self.update_side_panel_layout(window);
        if self.is_side_panel_full_view() || self.app_mode != TapeMode::App {
            self.tag_header_fold.set(None);
        }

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
                    .map(|d| corners.round(d))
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

        // The inner content div holds the actual visible window. Its
        // background is rounded, but its children are clipped to a
        // rectangle: the side panels painted into a corner round it
        // themselves (`WindowCorners`), and the catalog column keeps its
        // content out of the corners with its gutters (`catalog_gutters`).
        // The on_mouse_move stops propagation so that the
        // backdrop's resize cursor doesn't bleed into the content area.
        let can_drop_on_window = self.app_mode == TapeMode::App
            && self.status_view.can_import
            && self.overlays.iter().all(Overlay::is_menu);
        let content = div()
            .id("tape-root")
            .on_mouse_move(|_e, _, cx| cx.stop_propagation())
            .cursor(CursorStyle::Arrow)
            .map(|d| corners.round(d))
            .overflow_hidden()
            .key_context(
                if self.overlays.is_empty() && self.tracklist_view.replacement.is_none() {
                    "Tape"
                } else {
                    "TapeOverlay"
                },
            )
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(Self::toggle_filters_action))
            .on_action(cx.listener(Self::toggle_tracklist_action))
            .on_action(cx.listener(Self::open_search_action))
            .on_action(cx.listener(Self::toggle_playback_action))
            .on_action(cx.listener(Self::dismiss))
            .on_action(cx.listener(|this, _: &OpenSettings, window, cx| {
                this.open_settings_modal(window, cx)
            }))
            .on_action(cx.listener(|this, _: &ReportProblem, window, cx| {
                this.open_bug_report(window, cx)
            }))
            .on_action(cx.listener(|this, _: &ImportMusic, window, cx| {
                // As the header's import button: a device that can import,
                // into an open library.
                if this.app_mode == TapeMode::App && this.status_view.can_import {
                    this.open_library_onboarding_modal(
                        LibraryOnboardingModal::ImportMusic,
                        window,
                        cx,
                    );
                }
            }))
            .on_action(cx.listener(|this, _: &ReceiveMusic, window, cx| {
                if this.app_mode == TapeMode::App {
                    this.open_receive_modal(window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &EditMetadata, window, cx| {
                // Edit the selection on the visible surface.
                if this.app_mode == TapeMode::App && this.is_selection_visible() {
                    match this.selection.collections() {
                        Some(collections) => this.edit_collections(collections, window, cx),
                        None => {
                            let tracks = this.selection.tracks();
                            this.open_metadata_editor(tracks, EditorOrigin::Library, window, cx);
                        }
                    }
                }
            }))
            .on_action(|_: &Minimize, window, _| window.minimize_window())
            .on_action(|_: &Zoom, window, _| window.zoom_window())
            .map(|this| frame_overlay_actions(this, cx))
            .on_key_down(cx.listener(Self::handle_key_down))
            .on_mouse_move(cx.listener(Self::handle_global_mouse_move))
            .on_mouse_down(
                MouseButton::Navigate(NavigationDirection::Back),
                cx.listener(|this, _, _, cx| {
                    if this.app_mode == TapeMode::App
                        && this.overlays.is_empty()
                        && this.has_panel_pages()
                    {
                        this.panel_back(cx);
                    }
                }),
            )
            .on_mouse_up(MouseButton::Left, cx.listener(Self::handle_global_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::handle_global_mouse_up))
            .size_full()
            .bg(t.bg_base)
            .text_color(t.text_primary)
            .relative()
            .child(
                v_flex()
                    .size_full()
                    .child(self.surfaces.player_bar(
                        t.title_bar_height + self.top_panel_height().unwrap_or_default(),
                    ))
                    .when(self.app_mode != TapeMode::App, |this| {
                        let error = self.local_error.clone().or_else(|| {
                            self.status_view
                                .last_error
                                .as_ref()
                                .map(ToString::to_string)
                        });
                        this.child(
                            v_flex()
                                .flex_1()
                                .overflow_hidden()
                                .p(px(12.))
                                .when(!self.shows_onboarding_flow(), |this| {
                                    let modal_handles_error = matches!(
                                        self.overlays.last(),
                                        Some(Overlay::LibraryOnboarding(
                                            overlays::LibraryOnboarding::Create(_)
                                                | overlays::LibraryOnboarding::Join { .. }
                                        ))
                                    );
                                    this.when(!modal_handles_error, |this| {
                                        let notice = self
                                            .local_error
                                            .as_ref()
                                            .map(|detail| tape_app::ErrorNotice {
                                                title: "Something went wrong".to_owned(),
                                                detail: detail.clone(),
                                                wrong_code: false,
                                            })
                                            .or_else(|| {
                                                self.status_view
                                                    .last_error
                                                    .as_ref()
                                                    .map(tape_app::AppError::onboarding_notice)
                                            });
                                        this.when_some(notice, |this, notice| {
                                            this.child(div().mb_3().child(
                                                crate::components::library_onboarding_modal::error_note(
                                                    notice.title,
                                                    notice.detail,
                                                ),
                                            ))
                                        })
                                    })
                                    .child(self.render_empty_library(cx))
                                })
                                // It shows the error itself.
                                .when(self.shows_onboarding_flow(), |this| {
                                    this.child(self.render_onboarding_flow(error, cx))
                                }),
                        )
                    })
                    .when(self.app_mode == TapeMode::App, |this| {
                        this.child(
                            div()
                                .flex_1()
                                .flex_basis(relative(0.))
                                .relative()
                                .overflow_hidden()
                                .flex()
                                .when(self.is_filter_panel_open, |this| {
                                    this.child(self.surfaces.sidebar(self.sidebar_width()))
                                })
                                .child(self.surfaces.catalog())
                                .when(self.is_tracklist_panel_open, |this| {
                                    this.child(self.surfaces.tracklist())
                                }),
                        )
                    }),
            )
            .when(!self.overlays.is_empty(), |this| {
                this.child(self.surfaces.overlays())
            })
            .child(self.render_playback_confirmation(cx))
            // Over everything, menus too: in App mode only, the onboarding
            // shows its errors in place.
            .children(
                (self.app_mode == TapeMode::App)
                    .then(|| self.render_toast(cx))
                    .flatten(),
            )
            .when(can_drop_on_window, |this| {
                // Absolute topmost non-occluding layer so hovering external files
                // highlights the window without shifting layout, and drops land
                // cleanly even above an open menu backdrop.
                this.child(
                    div()
                        .id("window-drop-indicator")
                        .absolute()
                        .inset_0()
                        .map(|d| corners.round(d))
                        .drag_over::<ExternalPaths>(|style, _, _, _| {
                            style.border_2().border_color(theme().accent)
                        })
                        .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                            this.import_dropped_paths(paths.paths().to_vec(), window, cx);
                        })),
                )
            });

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
