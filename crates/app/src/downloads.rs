//! Downloading files from other devices, on demand (ADR 0005): the app's
//! side of `tape-transfer`.
//!
//! - [`AppShelf`]: what this device serves to ticket holders: the files the
//!   open library uses that the device storage has.
//! - [`AppStore`]: the device storage as downloads need it; files go to the
//!   app's folders.
//! - [`MemberSources`]: the members of the open library, and where they are.
//! - The downloader is the platform's ([`tape_downloader::platform`]): the
//!   app does not know which.
//! - [`start_downloads`]: per library session. [`download`] / [`cancel`]:
//!   the commands.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use tape_catalog::FileRole;
use tape_core::ops::BlobId;
use tape_core::{BlobId as BlobText, TrackFilter};
use tape_downloader::Downloader;
use tape_network::PeerId;
use tape_storage::{Origin, Status, StoredFile};
use tape_transfer::{
    DownloadState, Downloads, FileKind, InProgress, Shelf, Sources, Store, TicketDesk,
    TransferFuture, Wanted, sanitize_extension,
};
use tokio::runtime::Handle;

use crate::modes::app::AppState;
use crate::sync::AppPeers;
use crate::{AppCommand, AppError, AppResult, CommandSender, DownloadScope, Library};

/// Covers larger than this get no thumbnails (they would be read whole
/// into memory and decoded); the original is shown instead.
const MAX_THUMBNAIL_SOURCE: u64 = 32 << 20;

/// The views are refreshed at most this often while files arrive (and at
/// the end of each batch).
const REFRESH_EVERY: Duration = Duration::from_secs(1);

/// What this device serves: the files of the open library it has.
pub(crate) struct AppShelf {
    pub(crate) library: Library,
    pub(crate) peers: Arc<AppPeers>,
}

impl Shelf for AppShelf {
    fn library(&self) -> String {
        self.library.info.library_id.clone()
    }

    fn offer(&self, blobs: Vec<BlobId>) -> TransferFuture<'_, Vec<(BlobId, Option<String>)>> {
        Box::pin(async move {
            let texts: Vec<BlobText> = blobs.iter().map(|blob| BlobText::from(*blob)).collect();
            let Ok(used) = self.library.catalog.used_among(&texts).await else {
                return Vec::new();
            };
            let mut offered = Vec::new();
            for blob in blobs {
                if !used.contains(&BlobText::from(blob)) {
                    continue;
                }
                if let Ok(Some(path)) = self.library.files.locate(blob).await {
                    let extension = path
                        .extension()
                        .and_then(|extension| extension.to_str())
                        .and_then(sanitize_extension);
                    offered.push((blob, extension));
                }
            }
            offered
        })
    }

    fn locate(&self, blob: BlobId) -> TransferFuture<'_, Option<PathBuf>> {
        Box::pin(async move { self.library.files.locate(blob).await.ok().flatten() })
    }

    fn is_member(&self, peer: &PeerId) -> bool {
        self.peers.is_member(peer)
    }
}

/// Downloads go to the app's folders, recorded in the device storage.
pub(crate) struct AppStore {
    pub(crate) library: Library,
}

impl AppStore {
    fn path(&self, blob: BlobId, kind: FileKind, extension: Option<&str>) -> PathBuf {
        let blob = BlobText::from(blob);
        let storage = &self.library.storage;
        match kind {
            FileKind::Audio => storage.audio_path(&blob, extension),
            FileKind::Artwork => storage.artwork_original_path(&blob, extension),
        }
    }

    /// Thumbnails make covers quick to show; the original is enough without
    /// them.
    async fn make_thumbnails(&self, blob: BlobId, path: &Path) {
        let extension = path.extension().and_then(|extension| extension.to_str());
        if self.path(blob, FileKind::Artwork, extension) != path {
            return;
        }
        let Ok(metadata) = tokio::fs::metadata(path).await else {
            return;
        };
        if metadata.len() > MAX_THUMBNAIL_SOURCE {
            return;
        }
        if let Ok(bytes) = tokio::fs::read(path).await
            && let Err(error) = self
                .library
                .write_artwork_thumbnails(&BlobText::from(blob), &bytes)
                .await
        {
            eprintln!(
                "[tape-app] no thumbnails for a downloaded cover: {}",
                error.message
            );
        }
    }
}

impl Store for AppStore {
    fn absent(&self, wanted: Vec<Wanted>) -> TransferFuture<'_, Vec<Wanted>> {
        Box::pin(async move {
            let blobs: Vec<BlobId> = wanted.iter().map(|wanted| wanted.blob).collect();
            let Ok(rows) = self.library.files.get_many(&blobs).await else {
                return Vec::new();
            };
            wanted
                .into_iter()
                .filter(|wanted| match rows.get(&wanted.blob) {
                    None => true,
                    Some(file) => match file.status {
                        Status::Downloading => false,
                        Status::Missing => true,
                        Status::Present => !file.path.exists(),
                    },
                })
                .collect()
        })
    }

    fn destination(&self, wanted: &Wanted, extension: Option<&str>) -> PathBuf {
        self.path(wanted.blob, wanted.kind, extension)
    }

    fn begin<'a>(
        &'a self,
        wanted: &'a Wanted,
        path: &'a Path,
    ) -> TransferFuture<'a, Result<(), String>> {
        Box::pin(async move {
            let file = StoredFile {
                blob: wanted.blob,
                path: path.to_owned(),
                status: Status::Downloading,
                origin: Origin::App,
                size: wanted.size,
            };
            self.library
                .files
                .record(&[file])
                .await
                .map_err(|error| error.to_string())
        })
    }

    fn finish<'a>(
        &'a self,
        blob: BlobId,
        path: &'a Path,
    ) -> TransferFuture<'a, Result<(), String>> {
        Box::pin(async move {
            let finished = self
                .library
                .files
                .finish_download(blob, path)
                .await
                .map_err(|error| error.to_string())?;
            if finished {
                self.make_thumbnails(blob, path).await;
            }
            Ok(())
        })
    }

    fn abandon(&self, blob: BlobId) -> TransferFuture<'_, ()> {
        Box::pin(async move {
            match self.library.files.abandon_download(blob).await {
                Ok(Some(path)) => {
                    let _ = tokio::fs::remove_file(path).await;
                }
                Ok(None) => {}
                Err(error) => eprintln!("[tape-app] cannot abandon a download: {error}"),
            }
        })
    }

    fn in_progress(&self) -> TransferFuture<'_, Vec<InProgress>> {
        Box::pin(async move {
            self.library
                .files
                .with_status(Status::Downloading)
                .await
                .unwrap_or_default()
                .into_iter()
                .map(|file| InProgress {
                    blob: file.blob,
                    path: file.path,
                    size: file.size,
                })
                .collect()
        })
    }
}

/// The members of the open library (and the device it is being joined
/// from), and where they listen.
pub(crate) struct MemberSources {
    pub(crate) library: String,
    pub(crate) peers: Arc<AppPeers>,
}

impl Sources for MemberSources {
    fn library(&self) -> String {
        self.library.clone()
    }

    fn peers(&self) -> Vec<PeerId> {
        self.peers.sync_targets()
    }

    fn address(&self, peer: &PeerId) -> Option<SocketAddr> {
        tape_network::lan::Peers::addresses(&*self.peers, peer)
            .into_iter()
            .next()
    }
}

/// Start the session's downloads (nothing without a network): serve this
/// device's files to ticket holders, download with the platform's
/// downloader, and show the progress.
pub(crate) fn start_downloads(
    state: &AppState,
    runtime: &Handle,
    commands: CommandSender<AppCommand>,
) {
    let Some(lan) = state.network.lan.clone() else {
        return;
    };
    let peers = Arc::clone(&state.network.peers);
    let downloads = {
        let _entered = runtime.enter();
        let desk = TicketDesk::new(Arc::new(AppShelf {
            library: state.library.clone(),
            peers: Arc::clone(&peers),
        }));
        let server = crate::sync::AbortOnDrop(desk.start_server(&*lan));
        let tickets: Arc<dyn tape_network::files::Tickets> = desk;
        lan.serve_tickets(Some(Arc::clone(&tickets)));
        // When the session ends, this device stops serving the library: the
        // desk and its library are released (the next session serves its
        // own).
        let serving = StopServing {
            lan: Arc::clone(&lan),
            tickets,
            _server: server,
        };
        state.spawn_session_task(runtime, async move {
            let _serving = serving;
            std::future::pending::<()>().await
        });
        let (events, events_rx) = tokio::sync::mpsc::unbounded_channel();
        let downloader: Arc<dyn Downloader> = tape_downloader::platform(events);
        Downloads::start(
            Arc::clone(&lan),
            downloader,
            events_rx,
            Arc::new(AppStore {
                library: state.library.clone(),
            }),
            Arc::new(MemberSources {
                library: state.library.info.library_id.clone(),
                peers,
            }),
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

struct StopServing {
    lan: Arc<tape_network::lan::LanNetwork>,
    tickets: Arc<dyn tape_network::files::Tickets>,
    _server: crate::sync::AbortOnDrop,
}

impl Drop for StopServing {
    fn drop(&mut self) {
        self.lan.withdraw_tickets(&self.tickets);
    }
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

/// Download the files of `scope` this device does not have.
pub(crate) async fn download(state: &AppState, scope: DownloadScope) -> AppResult<()> {
    let downloads = state
        .downloads
        .get()
        .cloned()
        .ok_or_else(|| AppError::new("downloading needs the network, which is off"))?;
    let filter = match scope {
        DownloadScope::Track(track) => TrackFilter::Id(track),
        DownloadScope::Album(album) => TrackFilter::Album(album),
        DownloadScope::Tag(tag) => TrackFilter::HasTag(tag),
        DownloadScope::Library => TrackFilter::All,
    };
    let needed = state
        .library
        .catalog
        .files(filter)
        .await
        .map_err(|error| AppError::new(format!("catalog error: {error:?}")))?;
    let wanted: Vec<Wanted> = needed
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
    let queued = downloads.request(wanted).await;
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
