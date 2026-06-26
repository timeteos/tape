use std::collections::HashSet;
use std::ops::Range;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use tape_app::{
    AlbumSortAttribute, AppCommand, AppView, CatalogFilter, CatalogGroupSort, CatalogQuery,
    CatalogViewModel, CommandView, DEFAULT_TRACK_SORT, LibraryInfoViewModel, PlayerViewModel,
    ReplicationViewModel, SearchBarViewModel, SetupCommand, SetupView, StateView, StatusViewModel,
    TagsViewModel, TapeApp, TracklistViewModel,
};
use tape_core::TagId;
use tokio::sync::watch;

use crate::{MobileBridgeResult, dto::AppStateDto};

pub type SnapshotCallback = Arc<dyn Fn() + Send + Sync>;

pub struct ObserverHandle {
    stop: Arc<AtomicBool>,
}

impl ObserverHandle {
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MobileLibraryGroupBy {
    Track,
    Album,
    Artist,
}

pub struct MobileBridge {
    shell: TapeApp,
    observer: Mutex<Option<ObserverHandle>>,
}

impl MobileBridge {
    pub fn new(shell: TapeApp) -> Self {
        Self {
            shell,
            observer: Mutex::new(None),
        }
    }

    pub fn snapshot(&self) -> MobileBridgeResult<AppStateDto> {
        AppStateDto::try_from(self.shell.view_state())
    }

    pub fn set_search_query(&self, query: impl Into<String>) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::SetSearchQuery(query.into()))
    }

    pub fn set_library_group_by(&self, group_by: MobileLibraryGroupBy) -> MobileBridgeResult<()> {
        let app = self.app_command_view()?;
        let filter = tag_filter(&app.views.tags.view);
        let group_and_sort_by = match group_by {
            MobileLibraryGroupBy::Track => CatalogGroupSort::Track(current_track_sort(&app.views)),
            MobileLibraryGroupBy::Album => CatalogGroupSort::Album(current_album_sort(&app.views)),
            MobileLibraryGroupBy::Artist => CatalogGroupSort::Artist,
        };

        self.dispatch_app(AppCommand::SetCatalogQuery(CatalogQuery {
            group_and_sort_by,
            filter,
            requested_range: 0..200,
        }))
    }

    pub fn set_library_track_visible_range(&self, start: u32, end: u32) -> MobileBridgeResult<()> {
        let app = self.app_command_view()?;
        self.dispatch_app(AppCommand::SetCatalogQuery(CatalogQuery {
            group_and_sort_by: catalog_group(&app.views),
            filter: tag_filter(&app.views.tags.view),
            requested_range: start as usize..end as usize,
        }))
    }

    pub fn set_selected_tags(&self, tag_ids: Option<Vec<String>>) -> MobileBridgeResult<()> {
        let tag_ids = tag_ids.map(|ids| ids.into_iter().map(TagId::from).collect());
        self.dispatch_app(AppCommand::SetTagFilter { tag_ids })
    }

    pub fn refresh_library(&self) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::RefreshLibrary)
    }

    pub fn select_track(&self, _track_id: impl Into<String>) -> MobileBridgeResult<()> {
        // The current app model has no persistent selected-track state. Keep
        // this call as a no-op for the existing mobile long-press gesture.
        Ok(())
    }

    pub fn play_track(&self, track_id: impl Into<String>) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::PlayTrack(track_id.into().into()))
    }

    pub fn activate_track_from_view(
        &self,
        track_id: impl Into<String>,
        _shuffling: bool,
    ) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::PlayTrack(track_id.into().into()))
    }

    pub fn toggle_playback(&self) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::TogglePlayback)
    }

    pub fn seek_playback(&self, position_ms: u64) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::Seek(position_ms))
    }

    pub fn download_track(&self, track_id: impl Into<String>) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::DownloadTrack {
            track_id: track_id.into().into(),
        })
    }

    pub fn start_library_discovery(&self) -> MobileBridgeResult<()> {
        self.dispatch_setup(SetupCommand::StartLibraryDiscovery)
    }

    pub fn submit_pairing_code(&self, code: impl Into<String>) -> MobileBridgeResult<()> {
        let setup = self.setup_command_view()?;
        let peers = setup.views.replication.view.peers;
        let peer_id = match peers.as_slice() {
            [peer] => peer.id.clone(),
            [] => {
                return Err(crate::MobileBridgeError::new(
                    "no library peer is available for pairing",
                ));
            }
            _ => {
                return Err(crate::MobileBridgeError::new(
                    "multiple library peers are available; mobile pairing needs a peer selection",
                ));
            }
        };

        self.dispatch_setup(SetupCommand::SubmitPairingCode {
            peer_id,
            code: code.into(),
        })
    }

    /// Start watching all view model channels and call the provided callback whenever any changes.
    /// The callback just notifies; the caller should fetch the snapshot separately.
    pub fn start_observing(&self, callback: SnapshotCallback) {
        self.stop_observing();

        let stop = Arc::new(AtomicBool::new(false));
        let handle = ObserverHandle {
            stop: Arc::clone(&stop),
        };

        let shell = self.shell.clone();
        let mut current_mode = self.shell.mode();
        let mut receivers = SnapshotReceivers::from_state(self.shell.view_state());

        std::thread::Builder::new()
            .name("snapshot-observer".into())
            .spawn(move || {
                let rt = match tokio::runtime::Builder::new_current_thread()
                    .enable_time()
                    .build()
                {
                    Ok(rt) => rt,
                    Err(err) => {
                        eprintln!("[tape-mobile-bridge] failed to create observer runtime: {err}");
                        return;
                    }
                };

                rt.block_on(async {
                    loop {
                        if stop.load(Ordering::Relaxed) {
                            break;
                        }

                        let changed = tokio::select! {
                            _ = tokio::time::sleep(std::time::Duration::from_millis(250)) => {
                                let next_mode = shell.mode();
                                if next_mode != current_mode {
                                    current_mode = next_mode;
                                    receivers = SnapshotReceivers::from_state(shell.view_state());
                                    true
                                } else {
                                    false
                                }
                            },
                            r = wait_changed(&mut receivers.loading) => r,
                            r = wait_changed(&mut receivers.catalog) => r,
                            r = wait_changed(&mut receivers.player) => r,
                            r = wait_changed(&mut receivers.tracklist) => r,
                            r = wait_changed(&mut receivers.search) => r,
                            r = wait_changed(&mut receivers.status) => r,
                            r = wait_changed(&mut receivers.replication) => r,
                            r = wait_changed(&mut receivers.library_info) => r,
                            r = wait_changed(&mut receivers.tags) => r,
                        };

                        if !changed {
                            continue;
                        }

                        callback();
                        tokio::time::sleep(std::time::Duration::from_millis(16)).await;
                    }
                });

                eprintln!("[tape-mobile-bridge] observer thread exiting");
            })
            .expect("failed to spawn observer thread");

        *self.observer.lock().unwrap_or_else(|e| e.into_inner()) = Some(handle);
    }

    pub fn stop_observing(&self) {
        let mut slot = self.observer.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(handle) = slot.take() {
            handle.stop();
        }
    }

    fn dispatch_app(&self, command: AppCommand) -> MobileBridgeResult<()> {
        self.app_command_view()?.commands.dispatch(command)?;
        self.handle_pending_commands()
    }

    fn dispatch_setup(&self, command: SetupCommand) -> MobileBridgeResult<()> {
        self.setup_command_view()?.commands.dispatch(command)?;
        self.handle_pending_commands()
    }

    fn app_command_view(&self) -> MobileBridgeResult<CommandView<AppCommand, AppView>> {
        match self.shell.view_state() {
            StateView::App(app) => Ok(app),
            _ => Err(crate::MobileBridgeError::new(
                "app commands are not available in the active mode",
            )),
        }
    }

    fn setup_command_view(&self) -> MobileBridgeResult<CommandView<SetupCommand, SetupView>> {
        match self.shell.view_state() {
            StateView::Setup(setup) => Ok(setup),
            _ => Err(crate::MobileBridgeError::new(
                "setup commands are not available in the active mode",
            )),
        }
    }

    fn handle_pending_commands(&self) -> MobileBridgeResult<()> {
        loop {
            if !self.shell.handle_next_command()? {
                break;
            }
        }
        Ok(())
    }
}

struct SnapshotReceivers {
    loading: Option<watch::Receiver<String>>,
    catalog: Option<watch::Receiver<CatalogViewModel>>,
    player: Option<watch::Receiver<Option<PlayerViewModel>>>,
    tracklist: Option<watch::Receiver<TracklistViewModel>>,
    search: Option<watch::Receiver<SearchBarViewModel>>,
    status: Option<watch::Receiver<StatusViewModel>>,
    replication: Option<watch::Receiver<ReplicationViewModel>>,
    library_info: Option<watch::Receiver<LibraryInfoViewModel>>,
    tags: Option<watch::Receiver<TagsViewModel>>,
}

impl SnapshotReceivers {
    fn from_state(state: StateView) -> Self {
        let mut receivers = Self {
            loading: None,
            catalog: None,
            player: None,
            tracklist: None,
            search: None,
            status: None,
            replication: None,
            library_info: None,
            tags: None,
        };

        match state {
            StateView::Loading(message) => {
                receivers.loading = Some(message.updates);
            }
            StateView::Error(_) => {}
            StateView::Setup(setup) => {
                receivers.status = Some(setup.views.status.updates);
                receivers.replication = Some(setup.views.replication.updates);
            }
            StateView::App(app) => {
                receivers.catalog = Some(app.views.catalog.updates);
                receivers.player = Some(app.views.player.updates);
                receivers.tracklist = Some(app.views.tracklist.updates);
                receivers.search = Some(app.views.search.updates);
                receivers.status = Some(app.views.status.updates);
                receivers.replication = Some(app.views.replication.updates);
                receivers.library_info = Some(app.views.library_info.updates);
                receivers.tags = Some(app.views.tags.updates);
            }
        }

        receivers
    }
}

async fn wait_changed<T>(receiver: &mut Option<watch::Receiver<T>>) -> bool {
    match receiver {
        Some(receiver) => receiver.changed().await.is_ok(),
        None => std::future::pending().await,
    }
}

fn catalog_group(app: &AppView) -> CatalogGroupSort {
    match &app.catalog.view {
        CatalogViewModel::Tracks(view) => CatalogGroupSort::Track(view.sort),
        CatalogViewModel::Albums(view) => CatalogGroupSort::Album(view.sort),
        CatalogViewModel::Album(_) => CatalogGroupSort::Album(default_album_sort()),
        CatalogViewModel::Artists(_) | CatalogViewModel::Artist(_) => CatalogGroupSort::Artist,
    }
}

fn current_track_sort(app: &AppView) -> tape_app::TrackSortSpec {
    match &app.catalog.view {
        CatalogViewModel::Tracks(view) => view.sort,
        _ => DEFAULT_TRACK_SORT,
    }
}

fn current_album_sort(app: &AppView) -> [AlbumSortAttribute; 2] {
    match &app.catalog.view {
        CatalogViewModel::Albums(view) => view.sort,
        _ => default_album_sort(),
    }
}

fn default_album_sort() -> [AlbumSortAttribute; 2] {
    [Default::default(), Default::default()]
}

fn tag_filter(tags: &TagsViewModel) -> CatalogFilter {
    CatalogFilter::Tags(
        tags.selected_tags
            .as_ref()
            .map(|tags| tags.iter().cloned().collect::<HashSet<_>>()),
    )
}

#[allow(dead_code)]
fn requested_range(app: &AppView) -> Range<usize> {
    match &app.catalog.view {
        CatalogViewModel::Tracks(view) => view.visible_range.clone(),
        CatalogViewModel::Albums(view) => view.visible_range.clone(),
        CatalogViewModel::Artists(view) => view.visible_range.clone(),
        CatalogViewModel::Album(_) | CatalogViewModel::Artist(_) => 0..200,
    }
}
