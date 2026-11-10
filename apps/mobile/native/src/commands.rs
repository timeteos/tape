use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use tape_app::{
    AlbumSortAttribute, AppCommand, AppView, CatalogFilter, CatalogGroupSort, CatalogQuery,
    CatalogViewModel, CommandView, DEFAULT_TRACK_SORT, LibraryInfoViewModel, PlayerViewModel,
    SearchPaletteViewModel, SetupCommand, StateView, StatusViewModel, TagsViewModel, TapeApp,
    TracklistViewModel,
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

    pub fn request_notification_permission(&self) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::RequestNotificationPermission)
    }
    pub fn refresh_notification_permission(&self) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::RefreshNotificationPermission)
    }
    pub fn set_notification_preferences(
        &self,
        download_errors: Option<bool>,
        now_playing: Option<bool>,
    ) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::SetNotificationPreferences {
            download_errors,
            now_playing,
        })
    }

    pub fn snapshot(&self) -> MobileBridgeResult<AppStateDto> {
        AppStateDto::try_from(self.shell.view_state())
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

    /// Search the library: the answer comes back in the snapshot's `search`,
    /// with the text it answers (the desktop palette's command).
    pub fn search(&self, text: impl Into<String>) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::SearchPalette(text.into()))
    }

    /// Show an album's page in the catalog, as the desktop does from search.
    /// The tag selection is kept for when the library listing comes back.
    pub fn show_album(&self, album_id: impl Into<String>) -> MobileBridgeResult<()> {
        let app = self.app_command_view()?;
        self.dispatch_app(AppCommand::SetCatalogQuery(CatalogQuery {
            group_and_sort_by: catalog_group(&app.views),
            filter: CatalogFilter::Album(album_id.into().into()),
            requested_range: 0..200,
        }))
    }

    /// Show an artist's page in the catalog, as the desktop does from search.
    pub fn show_artist(&self, artist_id: impl Into<String>) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::SetCatalogQuery(CatalogQuery {
            group_and_sort_by: CatalogGroupSort::Artist,
            filter: CatalogFilter::Artist(artist_id.into().into()),
            requested_range: 0..200,
        }))
    }

    pub fn refresh_library(&self) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::RefreshLibrary)
    }

    /// Setup: create a new library on this device.
    pub fn create_library(&self, name: impl Into<String>) -> MobileBridgeResult<()> {
        self.dispatch_setup(SetupCommand::CreateLibrary { name: name.into() })
    }

    /// Setup: join a library shown on another device, with its code.
    pub fn join_library(&self, code: impl Into<String>) -> MobileBridgeResult<()> {
        self.dispatch_setup(SetupCommand::JoinLibrary { code: code.into() })
    }

    /// Show a pairing code (in the library info) to add a device.
    pub fn invite_device(&self) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::InviteDevice)
    }

    pub fn cancel_invitation(&self) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::CancelInvitation)
    }

    pub fn remove_device(&self, device_id: impl Into<String>) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::RemoveDevice {
            device_id: device_id.into(),
        })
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
        shuffling: bool,
    ) -> MobileBridgeResult<()> {
        let track = track_id.into().into();
        self.dispatch_app(if shuffling {
            AppCommand::PlayTrackShuffled(track)
        } else {
            AppCommand::PlayTrack(track)
        })
    }

    pub fn download_track(&self, track_id: impl Into<String>) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::Download(tape_app::DownloadScope::Track(
            track_id.into().into(),
        )))
    }

    pub fn download_library(&self) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::Download(tape_app::DownloadScope::Library))
    }

    pub fn next_track(&self) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::Skip)
    }
    pub fn previous_track(&self) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::Previous)
    }

    pub fn toggle_playback(&self) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::TogglePlayback)
    }

    pub fn seek_playback(&self, position_ms: u64) -> MobileBridgeResult<()> {
        self.dispatch_app(AppCommand::Seek(position_ms))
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
                        eprintln!("[tape-mobile] failed to create observer runtime: {err}");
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
                            r = wait_changed(&mut receivers.catalog) => r,
                            r = wait_changed(&mut receivers.player) => r,
                            r = wait_changed(&mut receivers.tracklist) => r,
                            r = wait_changed(&mut receivers.status) => r,
                            r = wait_changed(&mut receivers.library_info) => r,
                            r = wait_changed(&mut receivers.tags) => r,
                            r = wait_changed(&mut receivers.search) => r,
                        };

                        if !changed {
                            continue;
                        }

                        callback();
                        tokio::time::sleep(std::time::Duration::from_millis(16)).await;
                    }
                });

                eprintln!("[tape-mobile] observer thread exiting");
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
        Ok(())
    }

    fn dispatch_setup(&self, command: SetupCommand) -> MobileBridgeResult<()> {
        match self.shell.view_state() {
            StateView::Setup(setup) => {
                setup.commands.dispatch(command)?;
                Ok(())
            }
            _ => Err(crate::MobileBridgeError::new(
                "setup commands are not available in the active mode",
            )),
        }
    }

    fn app_command_view(&self) -> MobileBridgeResult<CommandView<AppCommand, AppView>> {
        match self.shell.view_state() {
            StateView::App(app) => Ok(app),
            _ => Err(crate::MobileBridgeError::new(
                "app commands are not available in the active mode",
            )),
        }
    }
}

struct SnapshotReceivers {
    catalog: Option<watch::Receiver<CatalogViewModel>>,
    player: Option<watch::Receiver<Option<PlayerViewModel>>>,
    tracklist: Option<watch::Receiver<TracklistViewModel>>,
    status: Option<watch::Receiver<StatusViewModel>>,
    library_info: Option<watch::Receiver<LibraryInfoViewModel>>,
    tags: Option<watch::Receiver<TagsViewModel>>,
    search: Option<watch::Receiver<SearchPaletteViewModel>>,
}

impl SnapshotReceivers {
    fn from_state(state: StateView) -> Self {
        let mut receivers = Self {
            catalog: None,
            player: None,
            tracklist: None,
            status: None,
            library_info: None,
            tags: None,
            search: None,
        };

        match state {
            StateView::Loading(_) | StateView::Error(_) => {}
            StateView::Setup(setup) => {
                receivers.status = Some(setup.views.status.updates);
            }
            StateView::App(app) => {
                receivers.catalog = Some(app.views.catalog.updates);
                receivers.player = Some(app.views.player.updates);
                receivers.tracklist = Some(app.views.tracklist.updates);
                receivers.status = Some(app.views.status.updates);
                receivers.library_info = Some(app.views.library_info.updates);
                receivers.tags = Some(app.views.tags.updates);
                receivers.search = Some(app.views.search_palette.updates);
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dto::AppStateDto;
    use std::time::{Duration, Instant};

    #[test]
    fn joining_with_an_invalid_code_exposes_the_app_error_in_the_setup_snapshot() {
        let dir = tempfile::tempdir().unwrap();
        let shell = TapeApp::open(tape_app::TapeAppConfig::new(
            "bridge-test",
            dir.path().join("app.db"),
        ))
        .unwrap();
        let bridge = MobileBridge::new(shell);
        bridge.join_library("bogus").unwrap();
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            let snapshot = bridge.snapshot().unwrap();
            let AppStateDto::Setup(setup) = &snapshot else {
                panic!("join failure left setup");
            };
            if let Some(error) = &setup.status.last_error {
                assert!(!error.is_empty());
                let json = serde_json::to_value(&snapshot).unwrap();
                assert_eq!(json["app"]["status"]["lastError"], *error);
                assert!(json["app"].get("replication").is_none());
                break;
            }
            assert!(
                Instant::now() < deadline,
                "join error never reached snapshot"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(bridge.download_track("1:1").is_err());
        assert!(bridge.download_library().is_err());
        assert!(bridge.play_track("1:1").is_err());
        assert!(bridge.next_track().is_err());
        assert!(bridge.previous_track().is_err());
        assert!(bridge.search("x").is_err());
    }

    fn wait_for_snapshot(
        bridge: &MobileBridge,
        what: &str,
        done: impl Fn(&AppStateDto) -> bool,
    ) -> AppStateDto {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let snapshot = bridge.snapshot().unwrap();
            if done(&snapshot) {
                return snapshot;
            }
            assert!(Instant::now() < deadline, "{what} never reached snapshot");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn a_search_answer_reaches_the_snapshot_and_wakes_the_observer() {
        let dir = tempfile::tempdir().unwrap();
        let mut config = tape_app::TapeAppConfig::new("bridge-test", dir.path().join("app.db"));
        config.files_path = dir.path().join("files");
        let bridge = crate::open_android_app_shell(config, dir.path().join("cache")).unwrap();
        bridge.create_library("Test").unwrap();
        wait_for_snapshot(&bridge, "the library", |snapshot| {
            matches!(snapshot, AppStateDto::Home(_))
        });

        let wakes = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counter = Arc::clone(&wakes);
        bridge.start_observing(Arc::new(move || {
            counter.fetch_add(1, Ordering::Relaxed);
        }));
        bridge.search("nothing here").unwrap();
        let snapshot = wait_for_snapshot(
            &bridge,
            "the search answer",
            |snapshot| matches!(snapshot, AppStateDto::Home(app) if app.search.query == "nothing here"),
        );
        let AppStateDto::Home(app) = snapshot else {
            unreachable!()
        };
        assert!(app.search.artists.is_empty());
        assert!(app.search.albums.is_empty());
        assert!(app.search.tracks.is_empty());
        let deadline = Instant::now() + Duration::from_secs(2);
        while wakes.load(Ordering::Relaxed) == 0 {
            assert!(Instant::now() < deadline, "the observer missed the answer");
            std::thread::sleep(Duration::from_millis(10));
        }
        bridge.stop_observing();
    }
}
