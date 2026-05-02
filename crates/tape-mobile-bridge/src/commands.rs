use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use tape_app::{AppShell, LibraryGroupBy};
use tape_core::TagId;

use crate::{MobileBridgeResult, dto::AppDto};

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
    shell: AppShell,
    observer: Mutex<Option<ObserverHandle>>,
}

impl MobileBridge {
    pub fn new(shell: AppShell) -> Self {
        Self {
            shell,
            observer: Mutex::new(None),
        }
    }

    pub fn snapshot(&self) -> MobileBridgeResult<AppDto> {
        AppDto::try_from(self.shell.view())
    }

    pub fn set_search_query(&self, query: impl Into<String>) -> MobileBridgeResult<()> {
        Ok(self.shell.set_search_query(query.into())?)
    }

    pub fn set_library_group_by(&self, group_by: LibraryGroupBy) -> MobileBridgeResult<()> {
        Ok(self.shell.set_group_by(group_by)?)
    }

    pub fn set_library_track_visible_range(&self, start: u32, end: u32) -> MobileBridgeResult<()> {
        Ok(self
            .shell
            .set_library_track_visible_range(start as usize, end as usize)?)
    }

    pub fn set_selected_tags(&self, tag_ids: Option<Vec<String>>) -> MobileBridgeResult<()> {
        let tags = tag_ids.map(|ids| ids.into_iter().map(TagId::from).collect());
        Ok(self.shell.set_selected_tags(tags)?)
    }

    pub fn refresh_library(&self) -> MobileBridgeResult<()> {
        Ok(self.shell.refresh_library()?)
    }

    pub fn select_track(&self, track_id: impl Into<String>) -> MobileBridgeResult<()> {
        Ok(self.shell.select_track(track_id.into())?)
    }

    pub fn play_track(&self, track_id: impl Into<String>) -> MobileBridgeResult<()> {
        Ok(self.shell.play_track(track_id.into())?)
    }

    pub fn activate_track_from_view(
        &self,
        track_id: impl Into<String>,
        shuffling: bool,
    ) -> MobileBridgeResult<()> {
        Ok(self
            .shell
            .activate_track_from_view(track_id.into(), shuffling)?)
    }

    pub fn toggle_playback(&self) -> MobileBridgeResult<()> {
        Ok(self.shell.toggle_playback()?)
    }

    pub fn seek_playback(&self, position_ms: u64) -> MobileBridgeResult<()> {
        Ok(self.shell.seek_playback(position_ms)?)
    }

    pub fn download_track_from_main_node(
        &self,
        track_id: impl Into<String>,
    ) -> MobileBridgeResult<()> {
        Ok(self.shell.download_track_from_main_node(track_id.into())?)
    }

    pub fn start_library_discovery(&self) -> MobileBridgeResult<()> {
        Ok(self.shell.start_library_discovery()?)
    }

    pub fn submit_pairing_code(&self, code: impl Into<String>) -> MobileBridgeResult<()> {
        Ok(self.shell.submit_pairing_code(code.into())?)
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

        let mut rx_library = self.shell.subscribe_library();
        let mut rx_player = self.shell.subscribe_player();
        let mut rx_tracklist = self.shell.subscribe_tracklist();
        let mut rx_search = self.shell.subscribe_search();
        let mut rx_status = self.shell.subscribe_status();
        let mut rx_replication = self.shell.subscribe_replication();
        let mut rx_library_info = self.shell.subscribe_library_info();
        let mut rx_tags = self.shell.subscribe_tags();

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
                            r = rx_library.changed() => r.is_ok(),
                            r = rx_player.changed() => r.is_ok(),
                            r = rx_tracklist.changed() => r.is_ok(),
                            r = rx_search.changed() => r.is_ok(),
                            r = rx_status.changed() => r.is_ok(),
                            r = rx_replication.changed() => r.is_ok(),
                            r = rx_library_info.changed() => r.is_ok(),
                            r = rx_tags.changed() => r.is_ok(),
                        };

                        if !changed {
                            // All senders dropped — nothing left to watch.
                            eprintln!(
                                "[tape-mobile-bridge] all watch channels closed, observer exiting"
                            );
                            break;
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
