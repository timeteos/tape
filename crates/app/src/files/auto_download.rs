//! Automatic downloads (ADR 0005): keep the tracks with any chosen tag
//! or the whole library on this device.
//!
//! One task per library session runs them. A run is asked for ([`AppState::auto_download_wanted`])
//! when the library opens, when the choices or the margin change, after a sync
//! round and when other devices change the catalog; asks that come while one
//! is waiting or running make one more run, not several. A run waits for the
//! downloads' queue to be empty, so that it never resumes a queue the user
//! paused nor adds to a long one, then queues the wanted audio files
//! that fit above the margin. Only the preferences are persisted: the catalog
//! and the device storage say what is missing.

use std::sync::{Arc, Mutex};

use tape_core::{LibraryId, TagId, TrackFilter};
use tape_transfer::DownloadState;
use tokio::runtime::Handle;
use tokio::sync::Notify;
use tokio::task::JoinHandle;

use crate::files::downloads::{MemberSources, free_space, wanted_files};
use crate::state::app::AppState;
use crate::{AppResult, AutoDownload, DeviceSettings};

#[derive(Default)]
pub(crate) struct AutomaticDownloads {
    pub(crate) wanted: Notify,
    /// Held while the choices or the margin change and while a run queues files
    /// from them, so that a run never acts on choices already replaced. True
    /// once leaving forgot the library: a preference edit still queued is dropped.
    pub(crate) preferences: tokio::sync::Mutex<bool>,
    task: Mutex<Option<JoinHandle<()>>>,
}

impl AutomaticDownloads {
    pub(crate) async fn stop(&self) {
        let task = self.task.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(task) = task {
            task.abort();
            let _ = task.await;
        }
    }
}

pub(crate) async fn set_tag(state: &AppState, tag: &TagId, keep: bool) -> AppResult<()> {
    update_preferences(state, |settings, id| {
        settings.set_auto_download_tag(id, tag, keep)
    })
    .await
}

pub(crate) async fn set_library(state: &AppState, keep: bool) -> AppResult<()> {
    update_preferences(state, |settings, id| {
        settings.set_auto_download_library(id, keep)
    })
    .await
}

async fn update_preferences(
    state: &AppState,
    edit: impl Fn(&mut DeviceSettings, &LibraryId),
) -> AppResult<()> {
    let forgotten = state.auto_download.preferences.lock().await;
    if *forgotten {
        return Ok(());
    }
    let library_id = &state.library.info.library_id;
    state
        .device
        .update_settings(|settings| edit(settings, library_id))
        .await?;
    // What stopped the last run was what the old choices wanted: the next run,
    // which may wait for the queue, says again what these ones want.
    state.publish_downloads(|view| {
        view.auto_download_stopped = None;
        view.warning = None;
    });
    state.auto_download_wanted();
    crate::catalog::tags::refresh_kept(state).await
}

pub(crate) fn wanted_tracks(state: &AppState) -> Option<TrackFilter> {
    let library_id = &state.library.info.library_id;
    state.device.settings.read(|settings| {
        settings
            .auto_downloads
            .get(library_id)
            .map(|choice| match choice {
                AutoDownload::All => TrackFilter::all(),
                AutoDownload::Tags(tags) => {
                    TrackFilter::has_any_tag(tags.iter().cloned().collect())
                }
            })
    })
}

/// For as long as the session lives, run when asked, first at once.
pub(crate) fn start(state: &AppState, runtime: &Handle) {
    state.auto_download_wanted();
    let session = state.clone();
    let mut task = state
        .auto_download
        .task
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    *task = Some(state.session_tasks.spawn_joinable(runtime, async move {
        loop {
            session.auto_download.wanted.notified().await;
            if let Err(error) = run(&session).await {
                log::warn!("automatic downloads failed: {error}");
            }
        }
    }));
}

/// Wait until nothing is queued. A queue the user paused (a full disk) is not
/// empty, so it stays paused and is never added to: only the user's next
/// download resumes it (ADR 0005, section 4).
pub(crate) async fn when_quiet(queue: &mut tokio::sync::watch::Receiver<DownloadState>) -> bool {
    queue
        .wait_for(DownloadState::can_start_background)
        .await
        .is_ok()
}

/// Queue the wanted audio files this device lacks, as many as
/// fit above the margin.
async fn run(state: &AppState) -> AppResult<()> {
    let Some(network) = &state.device.network else {
        return Ok(());
    };
    let mut queue = network.downloads.state();
    while queue.has_changed().is_ok() && when_quiet(&mut queue).await {
        let _preferences = state.auto_download.preferences.lock().await;
        if run_if_idle(state, network).await? {
            break;
        }
    }
    Ok(())
}

/// Returns false when a manual batch took the queue while we were preparing.
async fn run_if_idle(state: &AppState, network: &crate::device::Network) -> AppResult<bool> {
    let Some(filter) = wanted_tracks(state) else {
        state.publish_downloads(|view| view.auto_download_stopped = None);
        return Ok(true);
    };
    let wanted = state.library.catalog.audio_to_download(&filter).await?;
    let margin = state
        .device
        .settings
        .read(|settings| settings.auto_download_margin_bytes);
    // A disk whose space cannot be read has no limit to respect.
    let mut room = free_space(&state.library).map_or(u64::MAX, |free| free.saturating_sub(margin));
    let (mut fits, mut short) = (Vec::new(), 0u64);
    for file in wanted {
        if file.size_bytes <= room {
            room -= file.size_bytes;
            fits.push(file);
        } else {
            short = short.saturating_add(file.size_bytes);
        }
    }
    // Not a user command: a failure is not shown, the next run asks again.
    let sources = Arc::new(MemberSources {
        library: state.library.info.library_id.0.clone(),
        peers: Arc::clone(&network.peers),
        background: true,
    });
    let accepted = network
        .downloads
        .request_if_idle(wanted_files(fits), sources)
        .await;
    if accepted {
        state.publish_downloads(|view| view.auto_download_stopped = (short > 0).then_some(short));
    }
    Ok(accepted)
}
