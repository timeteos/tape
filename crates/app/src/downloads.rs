//! Downloading files from other devices, on demand (ADR 0005): the app's
//! side of `tape-transfer`.
//!
//! - [`AppFiles`]: the files this device sends to the others (the network
//!   serves them).
//! - [`AppStore`]: where downloads go: the app's storage, recorded in the
//!   library's `blob_cache` like imported files.
//! - [`MemberSources`]: the devices to ask: the members of the open library.
//! - [`FetcherFactory`]: **the part that differs per platform**, given in
//!   `TapeAppServices::fetcher`. [`LanFetcherFactory`] is the desktop one
//!   (and the default); mobile will bring its own. Nothing else changes.
//! - [`start_downloads`]: per library session.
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
use tape_transfer::{
    DownloadState, Downloads, Fetcher, FileKind, Sources, Store, TransferFuture, Wanted,
};
use tokio::runtime::Handle;

use crate::modes::app::AppState;
use crate::sync::AppPeers;
use crate::{AppCommand, AppError, AppResult, CommandSender, DownloadScope, Library};

/// Covers larger than this get no thumbnails (they would be read whole
/// into memory and decoded); the original is shown instead.
const MAX_THUMBNAIL_SOURCE: u64 = 32 << 20;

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
            if wanted.kind == FileKind::Artwork && wanted.size <= MAX_THUMBNAIL_SOURCE {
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

/// Makes the fetcher of the downloads: how bytes get from another device
/// into a file on this one. The one part of downloading that differs per
/// platform (ADR 0005).
pub trait FetcherFactory: Send + Sync {
    fn create(&self, network: &Arc<LanNetwork>) -> Arc<dyn Fetcher>;
}

/// The desktop fetcher: the network's Rust client, while the app runs.
pub struct LanFetcherFactory;

impl FetcherFactory for LanFetcherFactory {
    fn create(&self, network: &Arc<LanNetwork>) -> Arc<dyn Fetcher> {
        Arc::new(LanFetcher(Arc::clone(network)))
    }
}

/// Start the session's downloads (nothing without a network): serve this
/// device's files, download with the platform's fetcher, and show the
/// progress.
pub(crate) fn start_downloads(
    state: &AppState,
    fetcher: Arc<dyn FetcherFactory>,
    runtime: &Handle,
    commands: CommandSender<AppCommand>,
) {
    let Some(lan) = state.network.lan.clone() else {
        return;
    };
    lan.serve_files(Some(Arc::new(AppFiles {
        library: state.library.clone(),
    })));
    let downloads = {
        let _entered = runtime.enter();
        Downloads::start(
            fetcher.create(&lan),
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
        // The batch and its count of files done at the last refresh.
        let mut refreshed = ((0, 0), Instant::now());
        while progress.changed().await.is_ok() {
            let current = progress.borrow_and_update().clone();
            shown.publish_downloads(|view| show(view, &current));
            if needs_refresh(&current, refreshed) {
                refreshed = ((current.batch, current.done), Instant::now());
                let _ = commands.dispatch(AppCommand::RefreshLibrary);
            }
        }
    });
}

/// Show the files that arrived: as they come, without refreshing for every
/// one, and always at the end of a batch. `refreshed` is the batch and its
/// count of files done at the last refresh, and when it was.
fn needs_refresh(state: &DownloadState, refreshed: ((u64, usize), Instant)) -> bool {
    let (seen, at) = refreshed;
    (state.batch, state.done) != seen
        && state.done > 0
        && (state.is_idle() || at.elapsed() >= REFRESH_EVERY)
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

#[cfg(test)]
mod tests {
    use super::*;

    fn state(batch: u64, done: usize, waiting: usize) -> DownloadState {
        DownloadState {
            batch,
            done,
            waiting,
            ..DownloadState::default()
        }
    }

    #[test]
    fn the_views_are_refreshed_at_the_end_of_every_batch_and_not_too_often() {
        let just_now = Instant::now();
        let a_while_ago = just_now - REFRESH_EVERY;
        // The end of a batch: refreshed.
        assert!(needs_refresh(&state(1, 1, 0), ((0, 0), just_now)));
        // The next batch ends with the same count: refreshed too.
        assert!(needs_refresh(&state(2, 1, 0), ((1, 1), just_now)));
        // Nothing new since the last refresh.
        assert!(!needs_refresh(&state(2, 1, 0), ((2, 1), a_while_ago)));
        // Files arriving: at most every REFRESH_EVERY.
        assert!(!needs_refresh(&state(3, 2, 5), ((3, 1), just_now)));
        assert!(needs_refresh(&state(3, 2, 5), ((3, 1), a_while_ago)));
        // A new batch that has done nothing yet.
        assert!(!needs_refresh(&state(4, 0, 5), ((3, 2), a_while_ago)));
    }
}
