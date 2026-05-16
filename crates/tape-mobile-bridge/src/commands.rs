use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use tape_app::{AppCommand, AppState, LibraryGroupBy, TapeApp};
use tape_core::TagId;

use crate::{MobileBridgeResult, dto::StartupStateDto};

pub type SnapshotCallback = Arc<dyn Fn() + Send + Sync>;

pub struct ObserverHandle {
    stop: Arc<AtomicBool>,
}

impl ObserverHandle {
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }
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

    pub fn snapshot(&self) -> MobileBridgeResult<StartupStateDto> {
        StartupStateDto::try_from(self.shell.state())
    }

    pub fn set_search_query(&self, query: impl Into<String>) -> MobileBridgeResult<()> {
        Ok(self
            .shell
            .dispatch(AppCommand::SetSearchQuery(query.into()))?)
    }

    pub fn set_library_group_by(&self, group_by: LibraryGroupBy) -> MobileBridgeResult<()> {
        Ok(self.shell.dispatch(AppCommand::SetGroupBy(group_by))?)
    }

    pub fn set_library_track_visible_range(&self, start: u32, end: u32) -> MobileBridgeResult<()> {
        Ok(self
            .shell
            .dispatch(AppCommand::SetLibraryTrackVisibleRange {
                start: start as usize,
                end: end as usize,
            })?)
    }

    pub fn set_selected_tags(&self, tag_ids: Option<Vec<String>>) -> MobileBridgeResult<()> {
        let tags = tag_ids.map(|ids| ids.into_iter().map(TagId::from).collect());
        Ok(self.shell.dispatch(AppCommand::SetSelectedTags(tags))?)
    }

    pub fn refresh_library(&self) -> MobileBridgeResult<()> {
        Ok(self.shell.dispatch(AppCommand::RefreshLibrary)?)
    }

    pub fn select_track(&self, track_id: impl Into<String>) -> MobileBridgeResult<()> {
        Ok(self
            .shell
            .dispatch(AppCommand::SelectTrack(track_id.into().into()))?)
    }

    pub fn play_track(&self, track_id: impl Into<String>) -> MobileBridgeResult<()> {
        Ok(self
            .shell
            .dispatch(AppCommand::PlayTrack(track_id.into().into()))?)
    }

    pub fn activate_track_from_view(
        &self,
        track_id: impl Into<String>,
        shuffling: bool,
    ) -> MobileBridgeResult<()> {
        Ok(self.shell.dispatch(AppCommand::ActivateTrackFromView {
            track_id: track_id.into().into(),
            shuffling,
        })?)
    }

    pub fn toggle_playback(&self) -> MobileBridgeResult<()> {
        Ok(self.shell.dispatch(AppCommand::TogglePlayback)?)
    }

    pub fn seek_playback(&self, position_ms: u64) -> MobileBridgeResult<()> {
        Ok(self.shell.dispatch(AppCommand::Seek(position_ms))?)
    }

    pub fn download_track(&self, track_id: impl Into<String>) -> MobileBridgeResult<()> {
        Ok(self.shell.dispatch(AppCommand::DownloadTrack {
            track_id: track_id.into().into(),
        })?)
    }

    pub fn start_library_discovery(&self) -> MobileBridgeResult<()> {
        Ok(self.shell.dispatch(AppCommand::StartLibraryDiscovery)?)
    }

    pub fn submit_pairing_code(&self, code: impl Into<String>) -> MobileBridgeResult<()> {
        Ok(self
            .shell
            .dispatch(AppCommand::SubmitPairingCode(code.into()))?)
    }

    /// Start watching all view model channels and call the provided callback whenever any changes.
    /// The callback just notifies — the caller should fetch the snapshot separately.
    pub fn start_observing(&self, callback: SnapshotCallback) {
        // Stop any existing observer first.
        self.stop_observing();

        let stop = Arc::new(AtomicBool::new(false));
        let handle = ObserverHandle {
            stop: Arc::clone(&stop),
        };

        let shell = self.shell.clone();
        let mut rx_mode = self.shell.mode().updates;
        let state = self.shell.state();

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
                    let (
                        mut rx_library,
                        mut rx_player,
                        mut rx_tracklist,
                        mut rx_search,
                        mut rx_status,
                        mut rx_replication,
                        mut rx_library_info,
                        mut rx_tags,
                    ) = match state {
                        AppState::Error(status) => {
                            (None, None, None, None, Some(status.updates), None, None, None)
                        }
                        AppState::Setup(setup) => (
                            None,
                            None,
                            None,
                            None,
                            Some(setup.status.updates),
                            Some(setup.replication.updates),
                            None,
                            None,
                        ),
                        AppState::Home(home) => (
                            Some(home.library.updates),
                            Some(home.player.updates),
                            Some(home.tracklist.updates),
                            Some(home.search.updates),
                            Some(home.status.updates),
                            Some(home.replication.updates),
                            Some(home.library_info.updates),
                            Some(home.tags.updates),
                        ),
                    };

                    loop {
                        if stop.load(Ordering::Relaxed) {
                            break;
                        }

                        let mut mode_changed = false;
                        let changed = tokio::select! {
                            r = rx_mode.changed() => {
                                mode_changed = r.is_ok();
                                r.is_ok()
                            },
                            r = async { match &mut rx_library { Some(rx) => rx.changed().await.is_ok(), None => std::future::pending().await } } => r,
                            r = async { match &mut rx_player { Some(rx) => rx.changed().await.is_ok(), None => std::future::pending().await } } => r,
                            r = async { match &mut rx_tracklist { Some(rx) => rx.changed().await.is_ok(), None => std::future::pending().await } } => r,
                            r = async { match &mut rx_search { Some(rx) => rx.changed().await.is_ok(), None => std::future::pending().await } } => r,
                            r = async { match &mut rx_status { Some(rx) => rx.changed().await.is_ok(), None => std::future::pending().await } } => r,
                            r = async { match &mut rx_replication { Some(rx) => rx.changed().await.is_ok(), None => std::future::pending().await } } => r,
                            r = async { match &mut rx_library_info { Some(rx) => rx.changed().await.is_ok(), None => std::future::pending().await } } => r,
                            r = async { match &mut rx_tags { Some(rx) => rx.changed().await.is_ok(), None => std::future::pending().await } } => r,
                        };

                        if !changed {
                            // All senders dropped — nothing left to watch.
                            eprintln!(
                                "[tape-mobile-bridge] all watch channels closed, observer exiting"
                            );
                            break;
                        }

                        if mode_changed {
                            (
                                rx_library,
                                rx_player,
                                rx_tracklist,
                                rx_search,
                                rx_status,
                                rx_replication,
                                rx_library_info,
                                rx_tags,
                            ) = match shell.state() {
                                AppState::Error(status) => {
                                    (None, None, None, None, Some(status.updates), None, None, None)
                                }
                                AppState::Setup(setup) => (
                                    None,
                                    None,
                                    None,
                                    None,
                                    Some(setup.status.updates),
                                    Some(setup.replication.updates),
                                    None,
                                    None,
                                ),
                                AppState::Home(home) => (
                                    Some(home.library.updates),
                                    Some(home.player.updates),
                                    Some(home.tracklist.updates),
                                    Some(home.search.updates),
                                    Some(home.status.updates),
                                    Some(home.replication.updates),
                                    Some(home.library_info.updates),
                                    Some(home.tags.updates),
                                ),
                            };
                        }

                        callback();

                        // Debounce: coalesce rapid changes.
                        tokio::time::sleep(std::time::Duration::from_millis(16)).await;
                    }
                });

                eprintln!("[tape-mobile-bridge] observer thread exiting");
            })
            .expect("failed to spawn observer thread");

        *self.observer.lock().unwrap_or_else(|e| e.into_inner()) = Some(handle);
    }

    /// Stop the observer task if one is running.
    pub fn stop_observing(&self) {
        let mut slot = self.observer.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(handle) = slot.take() {
            handle.stop();
        }
    }
}
