//! Downloading files from other devices, on demand (ADR 0005): the app's
//! side of `tape-transfer`.
//!
//! - [`AppFiles`]: the files this device sends to the others (the network
//!   serves them).
//! - [`AppStore`]: where downloads go: the app's storage, recorded in the
//!   library's `blob_cache` like imported files.
//! - [`MemberSources`]: the devices to ask: the members of the open library.
//! - [`start_downloads`]: per library session, with the desktop fetcher.
//!   **Mobile will pass its own fetcher here**; nothing else changes.
//! - [`download`] / [`cancel`]: the commands.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use tape_catalog::{BlobCacheEntry, BlobCacheStatus, FileRole};
use tape_core::ops::BlobId;
use tape_core::{BlobId as BlobText, TrackFilter};
use tape_network::PeerId;
use tape_network::files::{Files, FilesFuture};
use tape_network::lan::LanNetwork;
use tape_transfer::lan::LanFetcher;
use tape_transfer::{DownloadState, Downloads, FileKind, Sources, Store, TransferFuture, Wanted};
use tokio::runtime::Handle;

use crate::modes::app::AppState;
use crate::sync::AppPeers;
use crate::{AppCommand, AppError, AppResult, CommandSender, DownloadScope, Library};

/// Files downloaded at once.
const WORKERS: usize = 3;
/// The views are refreshed at most this often while files arrive (and at
/// the end of each batch).
const REFRESH_EVERY: Duration = Duration::from_secs(1);

/// The files this device has, to send to the others.
pub(crate) struct AppFiles {
    pub(crate) library: Library,
}

impl Files for AppFiles {
    fn locate(&self, blob: BlobId) -> FilesFuture<'_, Option<PathBuf>> {
        Box::pin(async move { present_path(&self.library, blob).await })
    }
}

/// Where this device has the file, if it does.
async fn present_path(library: &Library, blob: BlobId) -> Option<PathBuf> {
    let entry = library
        .catalog
        .blob_entry(&BlobText::from(blob))
        .await
        .ok()??;
    (entry.status == BlobCacheStatus::Present)
        .then_some(entry.local_path)?
        .filter(|path| path.exists())
}

/// Downloads go to the app's storage, next to the files it makes itself
/// (covers), and are recorded in the library's `blob_cache`.
pub(crate) struct AppStore {
    pub(crate) library: Library,
}

impl AppStore {
    fn path(&self, wanted: &Wanted, extension: Option<&str>) -> PathBuf {
        let blob = BlobText::from(wanted.blob);
        let storage = &self.library.storage;
        match wanted.kind {
            FileKind::Audio => storage.audio_path(&blob, extension),
            FileKind::Artwork => storage.artwork_original_path(&blob, extension),
        }
    }
}

impl Store for AppStore {
    fn has<'a>(&'a self, wanted: &'a Wanted) -> TransferFuture<'a, bool> {
        Box::pin(async move { present_path(&self.library, wanted.blob).await.is_some() })
    }

    /// Next to where the file will be, so that taking it in is a rename.
    /// Its folder is made here: the download writes into it right away.
    fn partial_path(&self, wanted: &Wanted) -> PathBuf {
        let partial = self.path(wanted, None).with_extension("part");
        if let Some(folder) = partial.parent() {
            let _ = std::fs::create_dir_all(folder);
        }
        partial
    }

    fn store<'a>(
        &'a self,
        wanted: &'a Wanted,
        partial: PathBuf,
        extension: Option<String>,
    ) -> TransferFuture<'a, Result<(), String>> {
        Box::pin(async move {
            let path = self.path(wanted, extension.as_deref());
            tokio::fs::rename(&partial, &path)
                .await
                .map_err(|error| format!("cannot move the file into place: {error}"))?;
            let blob = BlobText::from(wanted.blob);
            if wanted.kind == FileKind::Artwork {
                // Thumbnails make covers quick to show; the original is
                // enough without them.
                if let Ok(bytes) = tokio::fs::read(&path).await
                    && let Err(error) = self.library.write_artwork_thumbnails(&blob, &bytes).await
                {
                    eprintln!(
                        "[tape-app] no thumbnails for a downloaded cover: {}",
                        error.message
                    );
                }
            }
            self.library
                .catalog
                .upsert_blob_entry(BlobCacheEntry {
                    blob_id: blob,
                    status: BlobCacheStatus::Present,
                    local_path: Some(path),
                    size_bytes: Some(wanted.size),
                })
                .await
                .map_err(|error| format!("cannot record the file: {error:?}"))
        })
    }
}

/// The members of the open library (and the device it is being joined
/// from).
pub(crate) struct MemberSources {
    pub(crate) peers: Arc<AppPeers>,
}

impl Sources for MemberSources {
    fn peers(&self) -> Vec<PeerId> {
        self.peers.sync_targets()
    }
}

/// Start the session's downloads: serve this device's files, download with
/// the network's client, and show the progress.
pub(crate) fn start_downloads(
    state: &AppState,
    lan: &Arc<LanNetwork>,
    runtime: &Handle,
    commands: CommandSender<AppCommand>,
) {
    lan.serve_files(Some(Arc::new(AppFiles {
        library: state.library.clone(),
    })));
    let downloads = {
        let _entered = runtime.enter();
        Downloads::start(
            Arc::new(LanFetcher(Arc::clone(lan))),
            Arc::new(AppStore {
                library: state.library.clone(),
            }),
            Arc::new(MemberSources {
                peers: Arc::clone(&state.network.peers),
            }),
            WORKERS,
        )
    };
    let mut progress = downloads.state();
    if state.downloads.set(Arc::new(downloads)).is_err() {
        return;
    }
    let shown = state.clone();
    state.spawn_session_task(runtime, async move {
        let mut refreshed = (0, Instant::now());
        while progress.changed().await.is_ok() {
            let current = progress.borrow_and_update().clone();
            shown.publish_downloads(|view| show(view, &current));
            // Show the files that arrived: as they come, without refreshing
            // for every one.
            let (done_then, at) = refreshed;
            if current.done != done_then && (current.is_idle() || at.elapsed() >= REFRESH_EVERY) {
                refreshed = (current.done, Instant::now());
                let _ = commands.dispatch(AppCommand::RefreshLibrary);
            }
        }
    });
}

fn show(view: &mut crate::DownloadsViewModel, state: &DownloadState) {
    view.waiting = state.waiting;
    view.running = state.running;
    view.done = state.done;
    view.failed = state.failed;
    view.bytes_total = state.bytes_total;
    view.bytes_done = state.bytes_done;
    view.failures = state
        .failures
        .iter()
        .map(|failure| failure.reason.clone())
        .collect();
}

/// Queue the files of `scope` that this device does not have.
pub(crate) async fn download(state: &AppState, scope: DownloadScope) -> AppResult<()> {
    let downloads = state
        .downloads
        .get()
        .ok_or_else(|| AppError::new("downloading needs the network, which is off"))?;
    let filter = match scope {
        DownloadScope::Track(track) => TrackFilter::Id(track),
        DownloadScope::Album(album) => TrackFilter::Album(album),
        DownloadScope::Tag(tag) => TrackFilter::HasTag(tag),
        DownloadScope::Library => TrackFilter::All,
    };
    let missing = state
        .library
        .catalog
        .missing_files(filter)
        .await
        .map_err(|error| AppError::new(format!("catalog error: {error:?}")))?;
    let wanted: Vec<Wanted> = missing
        .into_iter()
        .filter_map(|file| {
            let blob = BlobId::try_from(&file.blob_id).ok()?;
            let kind = match file.role {
                FileRole::Audio => FileKind::Audio,
                FileRole::Cover => FileKind::Artwork,
            };
            Some(Wanted {
                blob,
                kind,
                size: file.size_bytes,
            })
        })
        .collect();
    let queued = downloads.request(wanted);
    let message = (queued == 0).then(|| "Nothing to download".to_owned());
    state.publish_downloads(|view| view.message = message);
    Ok(())
}

pub(crate) fn cancel(state: &AppState) -> AppResult<()> {
    if let Some(downloads) = state.downloads.get() {
        downloads.cancel();
    }
    Ok(())
}
