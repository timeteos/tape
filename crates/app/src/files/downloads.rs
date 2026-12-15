//! Downloading files from other devices, on demand (ADR 0005): the app's
//! side of `tape-transfer`.
//!
//! - [`AppShelf`]: what this device serves to ticket holders: the files the
//!   open library uses that the device storage has.
//! - [`AppStore`]: the device storage as downloads need it; files go to the
//!   app's folders. One for the device: it knows of no library, and tells
//!   each change of a `downloading` row ([`RowChange`]).
//! - [`MemberSources`]: a library and its members, and where they are: given
//!   with each request.
//! - The downloader is the platform's ([`tape_downloader::platform`]): the
//!   app does not know which.
//! - Per library session: [`open_downloading`] then [`start_marks`] keep its
//!   `downloading` table in step with the device storage's rows;
//!   [`start_downloads`] serves the library and publishes the downloads'
//!   state as it changes.
//! - The commands ([`download`], [`cancel`], [`cancel_all`]) and the plans
//!   the UI reads before asking ([`plan_download`]).

use std::collections::{HashMap, HashSet, VecDeque};
use std::io::Read;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tape_catalog::{CollectionKind, FileRole};
use tape_core::TrackFilter;
use tape_core::ops::BlobId;
use tape_downloader::Downloader;
use tape_network::PeerId;
use tape_network::lan::LanNetwork;
use tape_storage::{ImageSize, Status, Storage, StoredFile};
use tape_transfer::{
    DownloadState, Downloads, FileKind, InProgress, Shelf, Sources, Store, TicketDesk,
    TransferFuture, Wanted, sanitize_extension,
};
use tokio::runtime::Handle;
use tokio::sync::broadcast;
use tokio::sync::broadcast::error::RecvError;

use crate::device::Network;
use crate::devices::sync::AppPeers;
use crate::state::app::AppState;
use crate::store::library::{
    discard_staged_artwork_thumbnails_blocking, image_size, image_size_of, partial_thumbnail_path,
    publish_staged_artwork_thumbnails_blocking, stage_artwork_thumbnails_blocking,
};
use crate::{
    AppError, AppResult, DownloadPlan, DownloadScope, DownloadsViewModel, FailedFile, Library,
    LibraryStorageService, RunningFile, StorageViewModel,
};

/// Covers larger than this get no thumbnails (they would be read whole
/// into memory and decoded); the original is shown instead.
const MAX_THUMBNAIL_SOURCE: u64 = 32 << 20;

/// The downloads are shown at most this often: bytes arrive far more often.
const PUBLISH_EVERY: Duration = Duration::from_millis(250);
/// Rolling window for download throughput.
const RATE_WINDOW: Duration = Duration::from_secs(4);
/// Minimum denominator so the first chunk does not spike the reported speed.
const RATE_MIN_SPAN: Duration = Duration::from_millis(500);
/// While active, refresh at least this often so a stalled transfer decays.
const RATE_STALE_TICK: Duration = Duration::from_secs(1);

/// This session's failed downloads, by blob: rows show them.
pub(crate) type Failures = HashMap<BlobId, String>;

/// Blobs queued for download and waiting for a ticket, shared across libraries.
pub(crate) type PendingDownloads = Arc<Mutex<HashSet<BlobId>>>;

/// Session-scoped download state applied when building track rows.
#[derive(Debug, Default)]
pub(crate) struct DownloadMarks {
    pub(crate) pending: HashSet<BlobId>,
    pub(crate) failures: Failures,
}

/// What this device serves: the files of the open library it has.
pub(crate) struct AppShelf {
    pub(crate) library: Library,
    pub(crate) peers: Arc<AppPeers>,
}

impl Shelf for AppShelf {
    fn library(&self) -> String {
        self.library.info.library_id.0.clone()
    }

    /// In two queries, without hashing anything: a file that went missing
    /// is not offered until something checks it again.
    fn offer(&self, blobs: Vec<BlobId>) -> TransferFuture<'_, Vec<(BlobId, Option<String>)>> {
        Box::pin(async move {
            let Ok(used) = self.library.catalog.used_among(&blobs).await else {
                return Vec::new();
            };
            let Ok(local) = self.library.local_files(blobs.iter()).await else {
                return Vec::new();
            };
            blobs
                .into_iter()
                .filter(|blob| used.contains(blob))
                .filter_map(|blob| {
                    let path = local.path(Some(&blob))?;
                    let extension = path
                        .extension()
                        .and_then(|extension| extension.to_str())
                        .and_then(sanitize_extension);
                    Some((blob, extension))
                })
                .collect()
        })
    }

    fn locate(&self, blob: BlobId) -> TransferFuture<'_, Option<PathBuf>> {
        Box::pin(async move { self.library.files.locate(blob).await.ok().flatten() })
    }

    fn is_member(&self, peer: &PeerId) -> bool {
        self.peers.is_member(peer)
    }
}

/// What a download did to its `downloading` or `pending_downloads` cache state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum RowChange {
    /// Requested and queued, waiting for a ticket.
    Queued(Vec<BlobId>),
    /// Left the queue before starting (cancelled, failed, or already present).
    Dequeued(Vec<BlobId>),
    /// The row was claimed: the file is being downloaded.
    Began(BlobId),
    /// The file arrived and was checked: it is present.
    Finished(BlobId, FileKind),
    /// The download ended without the file being taken in (failed,
    /// cancelled, or the file came from elsewhere meanwhile).
    Abandoned(BlobId),
}

/// Each change of a download row, as it happens; nobody listening
/// (no library open) is fine.
pub(crate) type RowChanges = broadcast::Sender<RowChange>;

/// Downloads go to the app's folders, recorded in the device storage. One
/// for the device: the files and their rows are the device's, whichever
/// library asked for them.
pub(crate) struct AppStore {
    pub(crate) files: Storage,
    pub(crate) paths: Arc<dyn LibraryStorageService>,
    /// Told of each row change: the open library follows them.
    pub(crate) changes: RowChanges,
    /// Blobs queued and waiting for a ticket.
    pub(crate) pending: PendingDownloads,
    /// What `verify` learned of a cover, waiting for settlement
    /// (`finish_many` stores and publishes it; `abandon` discards it).
    verified: Arc<Mutex<HashMap<BlobId, Verified>>>,
}

/// A verified cover: its thumbnails' `.part` files, and its pixel size.
struct Verified {
    thumbnails: Vec<(PathBuf, PathBuf)>,
    image: Option<ImageSize>,
}

impl AppStore {
    fn path(&self, blob: BlobId, kind: FileKind, extension: Option<&str>) -> PathBuf {
        match kind {
            FileKind::Audio => self.paths.audio_path(&blob, extension),
            FileKind::Artwork => self.paths.artwork_original_path(&blob, extension),
        }
    }

    fn in_progress_entry(&self, file: StoredFile) -> InProgress {
        let kind = if is_artwork_path(&*self.paths, &file.blob, &file.path) {
            FileKind::Artwork
        } else {
            FileKind::Audio
        };
        InProgress {
            blob: file.blob,
            kind,
            path: file.path,
            size: file.size,
        }
    }
}

fn is_artwork_path(paths: &dyn LibraryStorageService, blob: &BlobId, path: &Path) -> bool {
    path.parent()
        .is_some_and(|parent| paths.artwork_original_path(blob, None).parent() == Some(parent))
}

impl Store for AppStore {
    /// The files without a row. A missing file is not downloaded: it is
    /// shown as a problem, and what to do about it is the user's call
    /// (ADR 0005, section 3; [`download`] forgets it first when asked to).
    /// The rows are made true on the way, so that the views show it: a
    /// present file gone becomes missing, a missing file back at its place
    /// is hashed.
    fn absent(&self, wanted: Vec<Wanted>) -> TransferFuture<'_, Vec<Wanted>> {
        Box::pin(async move {
            let blobs: Vec<BlobId> = wanted.iter().map(|wanted| wanted.blob).collect();
            let Ok(rows) = self.files.get_many(&blobs).await else {
                return Vec::new();
            };
            let mut absent = Vec::new();
            for wanted in wanted {
                match rows.get(&wanted.blob).map(|file| file.status) {
                    None => absent.push(wanted),
                    Some(Status::Downloading) => {}
                    Some(Status::Present | Status::Missing) => {
                        let _ = self.files.locate(wanted.blob).await;
                    }
                }
            }
            absent
        })
    }

    fn destination(&self, wanted: &Wanted, extension: Option<&str>) -> PathBuf {
        self.path(wanted.blob, wanted.kind, extension)
    }

    fn begin_many<'a>(
        &'a self,
        destinations: &'a [(Wanted, PathBuf)],
    ) -> TransferFuture<'a, Result<Vec<bool>, String>> {
        Box::pin(async move {
            let files: Vec<_> = destinations
                .iter()
                .map(|(wanted, path)| StoredFile {
                    blob: wanted.blob,
                    path: path.clone(),
                    status: Status::Downloading,
                    size: wanted.size,
                    image: None,
                })
                .collect();
            self.files
                .claim_many(&files)
                .await
                .map_err(|error| error.to_string())
        })
    }

    fn verify<'a>(&'a self, row: &'a InProgress) -> TransferFuture<'a, bool> {
        Box::pin(async move {
            let InProgress {
                blob,
                kind,
                path,
                size,
            } = row.clone();
            let paths = Arc::clone(&self.paths);
            let verified = Arc::clone(&self.verified);
            tokio::task::spawn_blocking(move || {
                if kind != FileKind::Artwork {
                    return blob.is_content_of(&path, size);
                }
                if size > MAX_THUMBNAIL_SOURCE {
                    let image = image_size_of(&path);
                    let ok = blob.is_content_of(&path, size);
                    if ok {
                        verified.lock().unwrap_or_else(|e| e.into_inner()).insert(
                            blob,
                            Verified {
                                thumbnails: Vec::new(),
                                image,
                            },
                        );
                    }
                    return ok;
                }
                let Ok(file) = std::fs::File::open(path) else {
                    return false;
                };
                let mut bytes = Vec::with_capacity(size as usize);
                if file.take(size + 1).read_to_end(&mut bytes).is_err()
                    || bytes.len() as u64 != size
                    || blake3::hash(&bytes).as_bytes() != &blob.0
                {
                    return false;
                }
                let thumbnails = stage_artwork_thumbnails_blocking(&*paths, &blob, &bytes)
                    .unwrap_or_else(|error| {
                        log::warn!("no thumbnails for a downloaded cover: {error}");
                        Vec::new()
                    });
                verified.lock().unwrap_or_else(|e| e.into_inner()).insert(
                    blob,
                    Verified {
                        thumbnails,
                        image: image_size(&bytes),
                    },
                );
                true
            })
            .await
            .unwrap_or(false)
        })
    }

    fn finish_many<'a>(
        &'a self,
        files: &'a [InProgress],
    ) -> TransferFuture<'a, Result<(), String>> {
        Box::pin(async move {
            let mut verified: Vec<_> = {
                let mut map = self.verified.lock().unwrap_or_else(|e| e.into_inner());
                files.iter().map(|row| map.remove(&row.blob)).collect()
            };
            let downloads: Vec<_> = files
                .iter()
                .zip(&verified)
                .map(|(row, verified)| {
                    let image = verified.as_ref().and_then(|verified| verified.image);
                    (row.blob, row.path.as_path(), image)
                })
                .collect();
            let finished = self
                .files
                .finish_downloads(&downloads)
                .await
                .map_err(|error| error.to_string())?;
            {
                let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
                for row in files {
                    pending.remove(&row.blob);
                }
            }
            let mut to_publish = Vec::new();
            let mut to_discard = Vec::new();
            for ((row, &accepted), verified) in files.iter().zip(&finished).zip(verified.drain(..))
            {
                if let Some(Verified { thumbnails, .. }) = verified
                    && !thumbnails.is_empty()
                {
                    if accepted {
                        to_publish.push((row.blob, thumbnails));
                    } else {
                        to_discard.push(thumbnails);
                    }
                }
            }
            if !to_publish.is_empty() || !to_discard.is_empty() {
                let _ = tokio::task::spawn_blocking(move || {
                    for (blob, staged) in to_publish {
                        publish_staged_artwork_thumbnails_blocking(blob, &staged);
                    }
                    for staged in to_discard {
                        discard_staged_artwork_thumbnails_blocking(&staged);
                    }
                })
                .await;
            }
            for (row, finished) in files.iter().zip(finished) {
                let change = if finished {
                    let kind = if is_artwork_path(&*self.paths, &row.blob, &row.path) {
                        FileKind::Artwork
                    } else {
                        FileKind::Audio
                    };
                    RowChange::Finished(row.blob, kind)
                } else {
                    RowChange::Abandoned(row.blob)
                };
                let _ = self.changes.send(change);
                if !finished {
                    // Its row went elsewhere meanwhile. Remove our copy
                    // only if the new row does not use this path.
                    if let Ok(current) = self.files.get(row.blob).await
                        && current.is_none_or(|current| current.path != row.path)
                    {
                        let _ = tokio::fs::remove_file(&row.path).await;
                    }
                }
            }
            Ok(())
        })
    }

    fn abandon(&self, blob: BlobId, kind: FileKind) -> TransferFuture<'_, ()> {
        Box::pin(async move {
            self.pending
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&blob);
            let verified = self
                .verified
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&blob);
            if kind == FileKind::Artwork {
                let paths = Arc::clone(&self.paths);
                let _ = tokio::task::spawn_blocking(move || {
                    if let Some(verified) = verified {
                        discard_staged_artwork_thumbnails_blocking(&verified.thumbnails);
                    }
                    for spec in paths.artwork_thumbnail_specs() {
                        let path = paths.artwork_thumbnail_path(&blob, spec);
                        let _ = std::fs::remove_file(partial_thumbnail_path(&path));
                    }
                })
                .await;
            }
            match self.files.abandon_download(blob).await {
                Ok(Some(path)) => {
                    let _ = tokio::fs::remove_file(path).await;
                }
                Ok(None) => {}
                Err(error) => log::warn!("cannot abandon a download: {error}"),
            }
            let _ = self.changes.send(RowChange::Abandoned(blob));
        })
    }

    fn downloading(&self, blob: BlobId) -> TransferFuture<'_, Option<InProgress>> {
        Box::pin(async move {
            let file = self.files.get(blob).await.ok()??;
            (file.status == Status::Downloading).then(|| self.in_progress_entry(file))
        })
    }

    fn in_progress(&self) -> TransferFuture<'_, Vec<InProgress>> {
        Box::pin(async move {
            self.files
                .with_status(Status::Downloading)
                .await
                .unwrap_or_default()
                .into_iter()
                .map(|file| self.in_progress_entry(file))
                .collect()
        })
    }

    fn queued(&self, blobs: &[BlobId]) {
        if blobs.is_empty() {
            return;
        }
        {
            let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
            pending.extend(blobs.iter().copied());
        }
        let _ = self.changes.send(RowChange::Queued(blobs.to_vec()));
    }

    fn dequeued(&self, blobs: &[BlobId]) {
        if blobs.is_empty() {
            return;
        }
        {
            let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
            for blob in blobs {
                pending.remove(blob);
            }
        }
        let _ = self.changes.send(RowChange::Dequeued(blobs.to_vec()));
    }

    fn started(&self, blob: BlobId) {
        self.pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&blob);
        let _ = self.changes.send(RowChange::Began(blob));
    }
}

/// A library, and the devices the network trusts (its members, and the
/// device it is being joined from) and where they listen.
pub(crate) struct MemberSources {
    pub(crate) library: String,
    pub(crate) peers: Arc<AppPeers>,
    /// Asked by the app (covers), not by the user.
    pub(crate) background: bool,
}

impl MemberSources {
    /// The session's library's, on the device's network.
    fn of(state: &AppState, network: &Network) -> Arc<dyn Sources> {
        Arc::new(Self {
            library: state.library.info.library_id.0.clone(),
            peers: Arc::clone(&network.peers),
            background: false,
        })
    }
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

    fn member_failed(&self, _peer: &PeerId) {
        self.peers.sync_wanted.notify_one();
    }

    fn background(&self) -> bool {
        self.background
    }
}

/// The device's downloads, for as long as the app runs: one downloader,
/// whichever library is open. Must be called within the runtime.
pub(crate) fn start_device_downloads(
    lan: &Arc<LanNetwork>,
    files: Storage,
    paths: Arc<dyn LibraryStorageService>,
    changes: RowChanges,
    pending: PendingDownloads,
) -> Downloads {
    let (events, events_rx) = tokio::sync::mpsc::unbounded_channel();
    let downloader: Arc<dyn Downloader> = tape_downloader::platform(events);
    Downloads::start(
        Arc::clone(lan),
        downloader,
        events_rx,
        Arc::new(AppStore {
            files,
            paths,
            changes,
            pending,
            verified: Arc::new(Mutex::new(HashMap::new())),
        }),
    )
}

/// A library opens: its `downloading` and `pending_downloads` tables are set
/// from the device storage and queue before its first view; what was being
/// downloaded when it was last open may have ended since (another library was
/// open, or the app was killed). Subscribed to the row changes first, so that
/// none is missed between the read and [`start_marks`]: one already in the
/// table is applied again, to no effect.
pub(crate) async fn open_downloading(
    library: &Library,
    changes: &RowChanges,
    pending: &PendingDownloads,
) -> broadcast::Receiver<RowChange> {
    let receiver = changes.subscribe();
    reconcile_downloading(library, pending).await;
    receiver
}

/// The library's `downloading` and `pending_downloads` tables, and which
/// tracks are on this device, say what the device storage and queue say.
async fn reconcile_downloading(library: &Library, pending: &PendingDownloads) {
    mark_stored(library).await;
    let queued_set: HashSet<BlobId> = pending.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let downloading: Vec<BlobId> = match library.files.with_status(Status::Downloading).await {
        Ok(rows) => rows
            .into_iter()
            .filter(|row| !is_artwork_path(&*library.storage, &row.blob, &row.path))
            .map(|row| row.blob)
            .filter(|blob| !queued_set.contains(blob))
            .collect(),
        Err(error) => {
            log::warn!("cannot read the downloads: {error}");
            Vec::new()
        }
    };
    if let Err(error) = library.catalog.set_downloading(&downloading).await {
        log::warn!("cannot record the downloads in the library: {error:?}");
    }
    let queued: Vec<BlobId> = queued_set.into_iter().collect();
    if let Err(error) = library.catalog.set_pending_downloads(&queued).await {
        log::warn!("cannot record pending downloads in the library: {error:?}");
    }
}

/// The tracks on this device are those whose audio file the device storage
/// has. Called under [`crate::files::arrivals::Arrivals::hold`].
pub(crate) async fn mark_stored(library: &Library) {
    match library.files.with_status(Status::Present).await {
        Ok(rows) => {
            let stored: Vec<BlobId> = rows
                .into_iter()
                .filter(|row| !is_artwork_path(&*library.storage, &row.blob, &row.path))
                .map(|row| row.blob)
                .collect();
            if let Err(error) = library.catalog.reconcile_on_device(&stored).await {
                log::warn!("cannot record the files on this device: {error:?}");
            }
        }
        Err(error) => log::warn!("cannot read the device storage: {error}"),
    }
}

/// The download marks are written at most this often.
const MARKS_EVERY: Duration = Duration::from_secs(1);

/// For as long as the session lives, the library's `downloading` and
/// `pending_downloads` tables, and the tracks on this device, follow the row
/// changes: the changes of [`MARKS_EVERY`] in one write, after which the
/// files downloaded join the arrivals, to be reported. If some were missed
/// (lagged), they are set from the device storage and queue again, and the
/// unreported files join the arrivals. The views
/// are read again after each write: the downloads' own refresh may have come
/// first.
pub(crate) fn start_marks(
    state: &AppState,
    mut changes: broadcast::Receiver<RowChange>,
    runtime: &Handle,
) {
    let shown = state.clone();
    state.spawn_session_task(runtime, async move {
        let library = &shown.library;
        let mut next_write = tokio::time::Instant::now();
        loop {
            let mut marks = Marks::default();
            let received = marks.gather(&mut changes, next_write).await;
            let held = shown.arrivals.hold().await;
            match received {
                // The downloads finished meanwhile are among the unreported.
                Received::Lagged => {
                    reconcile_downloading(library, &shown.device.pending_downloads).await;
                    drop(held);
                    crate::files::arrivals::catch_up(&shown).await;
                }
                Received::Due | Received::Closed => {
                    let arrived = marks.write(library).await;
                    drop(held);
                    shown.arrivals.add_files(arrived);
                }
            }
            shown.files_changed();
            if received == Received::Closed {
                return;
            }
            next_write = tokio::time::Instant::now() + MARKS_EVERY;
        }
    });
}

/// How gathering the row changes of one write ended.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Received {
    /// The write is due.
    Due,
    /// Some changes were missed.
    Lagged,
    /// No more will come.
    Closed,
}

/// The row changes of one write, the last of each kind for each file.
#[derive(Default)]
struct Marks {
    /// Whether each file is waiting for a download.
    pending: HashMap<BlobId, bool>,
    /// Whether each file is being downloaded.
    downloading: HashMap<BlobId, bool>,
    finished: HashSet<BlobId>,
}

impl Marks {
    /// The next change, and those that come until `due`, with those already
    /// there then.
    async fn gather(
        &mut self,
        changes: &mut broadcast::Receiver<RowChange>,
        due: tokio::time::Instant,
    ) -> Received {
        let ended = |error| match error {
            RecvError::Lagged(_) => Received::Lagged,
            RecvError::Closed => Received::Closed,
        };
        match changes.recv().await {
            Ok(change) => self.add(change),
            Err(error) => return ended(error),
        }
        loop {
            tokio::select! {
                biased;
                () = tokio::time::sleep_until(due) => break,
                change = changes.recv() => match change {
                    Ok(change) => self.add(change),
                    Err(error) => return ended(error),
                },
            }
        }
        loop {
            match changes.try_recv() {
                Ok(change) => self.add(change),
                Err(broadcast::error::TryRecvError::Lagged(_)) => return Received::Lagged,
                Err(_) => return Received::Due,
            }
        }
    }

    fn add(&mut self, change: RowChange) {
        match change {
            RowChange::Queued(blobs) => self.pending.extend(blobs.into_iter().map(|b| (b, true))),
            RowChange::Dequeued(blobs) => {
                self.pending.extend(blobs.into_iter().map(|b| (b, false)));
            }
            // A download begun or ended is no longer queued.
            RowChange::Began(blob) => {
                self.pending.insert(blob, false);
                self.downloading.insert(blob, true);
            }
            RowChange::Finished(blob, kind) => {
                self.pending.insert(blob, false);
                self.downloading.insert(blob, false);
                if kind == FileKind::Audio {
                    self.finished.insert(blob);
                }
            }
            RowChange::Abandoned(blob) => {
                self.pending.insert(blob, false);
                self.downloading.insert(blob, false);
            }
        }
    }

    /// Returns the downloaded files the device storage has: they arrived.
    async fn write(self, library: &Library) -> Vec<BlobId> {
        fn split(marks: HashMap<BlobId, bool>) -> (Vec<BlobId>, Vec<BlobId>) {
            let (yes, no): (Vec<_>, Vec<_>) = marks.into_iter().partition(|(_, mark)| *mark);
            let blobs = |marks: Vec<(BlobId, bool)>| marks.into_iter().map(|(b, _)| b).collect();
            (blobs(yes), blobs(no))
        }
        let (queued, unqueued) = split(self.pending);
        let (began, ended) = split(self.downloading);
        // Only what the device storage has: a file finished, then deleted.
        let finished: Vec<BlobId> = self.finished.into_iter().collect();
        let arrived = crate::files::arrivals::present(library, &finished)
            .await
            .unwrap_or_else(|error| {
                log::warn!("cannot read the device storage: {error}");
                Vec::new()
            });
        let changes = tape_catalog::DownloadChanges {
            queued,
            unqueued,
            began,
            ended,
            arrived,
        };
        if let Err(error) = library.catalog.record_download_changes(&changes).await {
            log::warn!("cannot record the downloads in the library: {error:?}");
        }
        changes.arrived
    }
}

/// What this device serves to ticket holders, until dropped: then the
/// library is no longer served (unless a newer session serves already).
struct Serving {
    lan: Arc<LanNetwork>,
    tickets: Arc<dyn tape_network::files::Tickets>,
    _server: crate::devices::sync::AbortOnDrop,
}

impl Drop for Serving {
    fn drop(&mut self) {
        self.lan.withdraw_tickets(&self.tickets);
    }
}

/// The open library's part, for as long as its session lives: serve its
/// files to ticket holders, and show the device's downloads.
pub(crate) fn start_downloads(state: &AppState, runtime: &Handle) {
    let Some(network) = &state.device.network else {
        return;
    };
    let (lan, downloads) = (network.lan.clone(), &network.downloads);
    let serving = {
        let _entered = runtime.enter();
        let desk = TicketDesk::new(Arc::new(AppShelf {
            library: state.library.clone(),
            peers: Arc::clone(&network.peers),
        }));
        let server = crate::devices::sync::AbortOnDrop(desk.start_server(&*lan));
        let tickets: Arc<dyn tape_network::files::Tickets> = desk;
        lan.serve_tickets(Some(Arc::clone(&tickets)));
        Serving {
            lan,
            tickets,
            _server: server,
        }
    };
    let mut progress = downloads.state();
    let shown = state.clone();
    let mut alerts = crate::notifications::DownloadAlerts::existing(&progress.borrow());
    state.spawn_session_task(runtime, async move {
        // Dropped when the session's tasks are aborted.
        let _serving = serving;
        let mut generation = progress.borrow().generation;
        let mut rate = TransferRate::new(&progress.borrow());
        loop {
            let mut current = progress.borrow_and_update().clone();
            let now = Instant::now();
            let bytes_per_second = rate.observe(&current, now);
            // Before publishing: the names are read from the node it updates.
            for failure in &mut current.failures {
                failure.reason = shown.with_device_names(&failure.reason);
            }
            shown.publish_downloads(|view| show(view, &current, bytes_per_second));
            if let Some((reason, count)) = alerts.observe(&current, now) {
                shown.notifications.download_error(reason, count);
            }
            // Files changed: what the screen shows of them is read again.
            if current.generation != generation {
                generation = current.generation;
                shown.files_changed();
            }
            tokio::time::sleep(PUBLISH_EVERY).await;
            if current.is_idle() {
                if progress.changed().await.is_err() {
                    break;
                }
            } else if let Ok(Err(_)) =
                tokio::time::timeout(RATE_STALE_TICK, progress.changed()).await
            {
                break;
            }
        }
    });
}

/// Rolling transfer throughput across active downloads.
#[derive(Default)]
struct TransferRate {
    samples: VecDeque<(Instant, u64)>,
    batch_id: Option<u64>,
    last_transferred: u64,
    started_at: Option<Instant>,
}

impl TransferRate {
    /// Seed from the engine's current state so switching libraries mid-batch
    /// does not count bytes transferred before this session opened.
    fn new(initial: &DownloadState) -> Self {
        Self {
            samples: VecDeque::new(),
            batch_id: Some(initial.batch_id),
            last_transferred: if initial.is_idle() {
                0
            } else {
                initial.transferred_bytes
            },
            started_at: None,
        }
    }

    fn clear_samples(&mut self) {
        self.samples.clear();
        self.started_at = None;
    }

    fn observe(&mut self, state: &DownloadState, now: Instant) -> Option<u64> {
        if state.is_idle() {
            self.clear_samples();
            self.batch_id = Some(state.batch_id);
            self.last_transferred = 0;
            return None;
        }
        if state.paused.is_some() {
            self.clear_samples();
            self.batch_id = Some(state.batch_id);
            self.last_transferred = state.transferred_bytes;
            return None;
        }
        // A new batch started (even if the watch skipped the idle state between
        // batches): reset samples and count its bytes from zero.
        if self.batch_id != Some(state.batch_id) {
            self.clear_samples();
            self.batch_id = Some(state.batch_id);
            self.last_transferred = 0;
        }
        if state.running.values().any(|(received, _)| *received > 0) && self.started_at.is_none() {
            self.started_at = Some(now);
        }
        let delta = state
            .transferred_bytes
            .saturating_sub(self.last_transferred);
        self.last_transferred = state.transferred_bytes;
        if delta > 0 {
            self.started_at.get_or_insert(now);
            self.samples.push_back((now, delta));
        }
        while let Some(&(at, _)) = self.samples.front() {
            if now.saturating_duration_since(at) > RATE_WINDOW {
                self.samples.pop_front();
            } else {
                break;
            }
        }
        if self.samples.is_empty() {
            return None;
        }
        let bytes: u64 = self.samples.iter().map(|(_, bytes)| *bytes).sum();
        let started = self.started_at.unwrap_or(now);
        let window_start = now.checked_sub(RATE_WINDOW).unwrap_or(started);
        let oldest = started.max(window_start);
        let span = now.saturating_duration_since(oldest).max(RATE_MIN_SPAN);
        let rate = (bytes as f64 / span.as_secs_f64()).round() as u64;
        (rate > 0).then_some(rate)
    }
}

fn show(view: &mut DownloadsViewModel, state: &DownloadState, bytes_per_second: Option<u64>) {
    view.active = !state.is_queue_empty() || !state.failures.is_empty();
    view.remaining = state.remaining;
    view.remaining_bytes = state.remaining_bytes;
    view.done = state.done;
    view.done_bytes = state.done_bytes;
    view.covers_remaining = state.covers_remaining;
    view.covers_done = state.covers_done;
    view.bytes_per_second = bytes_per_second;
    view.running = (state.running.iter())
        .filter(|(_, (received, _))| *received > 0)
        .map(|(blob, (received, size))| RunningFile {
            blob: *blob,
            received: *received,
            size: *size,
        })
        .collect();
    view.running.sort_by_key(|file| file.blob);
    view.finished = state.finished.clone();
    view.failures = (state.failures.iter())
        .map(|failure| FailedFile {
            blob: failure.blob,
            reason: failure.reason.clone(),
        })
        .collect();
    view.paused = state.paused.clone();
}

/// This session's pending and failed downloads, for rows.
pub(crate) fn download_marks(state: &AppState) -> DownloadMarks {
    let pending = state
        .device
        .pending_downloads
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    DownloadMarks {
        pending,
        failures: failures(state),
    }
}

/// This session's failed downloads, for rows.
pub(crate) fn failures(state: &AppState) -> Failures {
    let Some(network) = &state.device.network else {
        return Failures::new();
    };
    let current = network.downloads.state().borrow().failures.clone();
    current
        .into_iter()
        .map(|failure| {
            let reason = state.with_device_names(&failure.reason);
            (failure.blob, reason)
        })
        .collect()
}

/// The tracks of a scope.
pub(crate) fn scope_filter(scope: &DownloadScope) -> TrackFilter {
    match scope {
        DownloadScope::Track(track) => TrackFilter::id(track.clone()),
        DownloadScope::Tracks(tracks) => TrackFilter::Ids(tracks.clone()),
        DownloadScope::Files(blobs) => TrackFilter::Files(blobs.clone()),
        DownloadScope::Albums(albums) => TrackFilter::Albums(albums.clone()),
        DownloadScope::Artists(artists) => TrackFilter::Artists(artists.clone()),
        DownloadScope::Tags(tags) => TrackFilter::has_all_tags(tags.clone()),
        DownloadScope::Library => TrackFilter::All,
    }
}

/// Download the files of `scope` this device does not have.
pub(crate) async fn download(state: &AppState, scope: DownloadScope) -> AppResult<()> {
    let result = download_inner(state, scope).await;
    if let Err(error) = &result {
        state.notifications.download_error(error.to_string(), 1);
    }
    result
}

async fn download_inner(state: &AppState, scope: DownloadScope) -> AppResult<()> {
    let filter = scope_filter(&scope);
    let needed = state.library.catalog.files(filter.clone()).await?;
    let audio: Vec<BlobId> = needed
        .iter()
        .filter(|file| file.role == FileRole::Audio)
        .map(|file| file.blob_id)
        .collect();
    // The files this device has are marked first, network or not.
    crate::files::arrivals::found_present(state, &audio).await;
    let network = (state.device.network)
        .as_ref()
        .ok_or(AppError::Unavailable(
            "downloading needs the network, which is off",
        ))?;
    // One track asked for alone: its file, gone missing, is fetched again.
    if matches!(scope, DownloadScope::Track(_)) {
        forget_missing(&state.library.files, &audio).await;
    }
    let (_, needed_bytes) = state.library.catalog.to_download(&filter).await?;
    if let Some(free) = free_space(&state.library)
        && needed_bytes > free
    {
        return Err(AppError::NotEnoughSpace {
            needed_mb: needed_bytes / 1_000_000,
            free_mb: free / 1_000_000,
        });
    }
    let queued = (network.downloads)
        .request(wanted_files(needed), MemberSources::of(state, network))
        .await;
    let message = (queued == 0).then(|| "Nothing to download".to_owned());
    state.publish_downloads(|view| {
        view.message = message;
        view.warning = None;
    });
    if queued == 0 {
        // No file will change: show the files just found missing now.
        state.files_changed();
    }
    Ok(())
}

/// The rows of these files that say `Missing`, unless the file is back:
/// forgotten, so that they are downloaded.
async fn forget_missing(files: &Storage, blobs: &[BlobId]) {
    for &blob in blobs {
        let missing = matches!(
            files.get(blob).await,
            Ok(Some(StoredFile {
                status: Status::Missing,
                ..
            }))
        );
        // `locate` hashes a missing file found back at its place.
        if missing
            && matches!(files.locate(blob).await, Ok(None))
            && let Err(error) = files.forget_missing(blob).await
        {
            log::warn!("cannot forget a missing file: {error}");
        }
    }
}

/// The space left where downloaded files go, if it can be read.
pub(crate) fn free_space(library: &Library) -> Option<u64> {
    fs4::available_space(files_folder(library)?).ok()
}

/// The nearest existing folder of where downloaded audio files go.
pub(crate) fn files_folder(library: &Library) -> Option<PathBuf> {
    let probe = library.storage.audio_path(&BlobId([0; 32]), None);
    let folder = probe.ancestors().skip(1).find(|folder| folder.exists())?;
    Some(folder.to_owned())
}

pub(crate) fn wanted_files(files: Vec<tape_catalog::NeededFile>) -> Vec<Wanted> {
    files
        .into_iter()
        .map(|file| {
            let kind = match file.role {
                FileRole::Audio => FileKind::Audio,
                FileRole::Cover => FileKind::Artwork,
            };
            Wanted {
                blob: file.blob_id,
                kind,
                size: file.size_bytes,
            }
        })
        .collect()
}

/// Download every cover of the library this device lacks, after
/// each sync (ADR 0005, "Covers"). Not a user command: no message, and its
/// failures are not shown (the next sync asks again). Only queues; the
/// downloads go on in the background. Files already queued or being
/// downloaded are not asked twice (`Downloads::request`).
pub(crate) async fn download_covers(state: &AppState) -> AppResult<()> {
    let Some(network) = &state.device.network else {
        return Ok(());
    };
    let all = state.library.catalog.covers().await?;
    let blobs: Vec<BlobId> = all.iter().map(|cover| cover.blob_id).collect();
    let rows = state.library.files.get_many(&blobs).await?;
    let mut covers = Vec::new();
    for cover in all {
        let Some(row) = rows.get(&cover.blob_id) else {
            covers.push(cover);
            continue;
        };
        let here = match row.status {
            Status::Downloading => true,
            // The usual case, with no database read.
            Status::Present if tokio::fs::try_exists(&row.path).await.unwrap_or(false) => true,
            // Marks a vanished file Missing, or finds a Missing one back.
            _ => state.library.files.locate(cover.blob_id).await?.is_some(),
        };
        if !here {
            // Artwork is always restored; missing audio still requires
            // a user action. Forget only a confirmed Missing row.
            state.library.files.forget_missing(cover.blob_id).await?;
            covers.push(cover);
        }
    }
    if covers.is_empty() {
        return Ok(());
    }
    let sources = Arc::new(MemberSources {
        library: state.library.info.library_id.0.clone(),
        peers: Arc::clone(&network.peers),
        background: true,
    });
    network
        .downloads
        .request(wanted_files(covers), sources)
        .await;
    Ok(())
}

/// Stop downloading the scope's files, audio and covers.
pub(crate) async fn cancel(state: &AppState, scope: &DownloadScope) -> AppResult<()> {
    let Some(network) = &state.device.network else {
        return Ok(());
    };
    let files = state.library.catalog.files(scope_filter(scope)).await?;
    let blobs = (files.iter()).map(|file| file.blob_id).collect();
    network.downloads.cancel(blobs).await;
    Ok(())
}

/// Stop every download queued or running. Automatic downloads, if on, will
/// queue their tracks again after the next sync: say so.
pub(crate) async fn cancel_all(state: &AppState) {
    if let Some(network) = &state.device.network {
        network.downloads.cancel_all().await;
    }
    let warning = super::auto_download::wanted_tracks(state).map(|_| {
        "Automatic downloads are still on: their tracks will download again \
         after the next sync. Turn them off in Settings."
            .to_owned()
    });
    state.publish_downloads(|view| view.warning = warning);
}

pub(crate) fn clear_failures(state: &AppState) {
    if let Some(network) = &state.device.network {
        network.downloads.clear_failures();
    }
}

/// What downloading `scope` would fetch: the tracks whose file is neither
/// here nor coming, the devices that have them, and the space left.
pub(crate) async fn plan_download(
    state: &AppState,
    scope: &DownloadScope,
) -> AppResult<DownloadPlan> {
    let catalog = &state.library.catalog;
    let filter = scope_filter(scope);
    let (tracks, bytes) = catalog.to_download(&filter).await?;
    Ok(DownloadPlan {
        tracks,
        bytes,
        sources: catalog.download_sources(&filter).await?,
        free_bytes: free_space(&state.library),
    })
}

/// What the library has on this device, by `kind`, and the disk's space.
pub(crate) async fn storage(state: &AppState, kind: CollectionKind) -> AppResult<StorageViewModel> {
    let catalog = &state.library.catalog;
    let library = catalog.collection_files(&TrackFilter::All).await?;
    let collections = catalog.stored_collections(kind).await?;
    let folder = files_folder(&state.library);
    Ok(StorageViewModel {
        library,
        free_bytes: folder.as_ref().and_then(|f| fs4::available_space(f).ok()),
        total_bytes: folder.as_ref().and_then(|f| fs4::total_space(f).ok()),
        collections,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_download_begun_or_ended_is_no_longer_queued() {
        let (a, b, c) = (BlobId([1; 32]), BlobId([2; 32]), BlobId([3; 32]));
        let mut marks = Marks::default();
        marks.add(RowChange::Queued(vec![a, b, c]));
        marks.add(RowChange::Began(a));
        marks.add(RowChange::Finished(a, FileKind::Audio));
        marks.add(RowChange::Began(b));
        marks.add(RowChange::Abandoned(b));
        marks.add(RowChange::Finished(c, FileKind::Artwork));
        assert!(marks.pending.values().all(|queued| !queued));
        assert!(marks.downloading.values().all(|downloading| !downloading));
        // Covers are not tracks' files.
        assert_eq!(marks.finished, HashSet::from([a]));
    }

    fn active_state(batch_id: u64, transferred_bytes: u64) -> DownloadState {
        let mut state = DownloadState {
            batch_id,
            remaining: 1,
            remaining_bytes: 10_000_000,
            transferred_bytes,
            ..DownloadState::default()
        };
        state
            .running
            .insert(BlobId([1; 32]), (transferred_bytes, 10_000_000));
        state
    }

    #[test]
    fn transfer_rate_tracks_rolling_throughput_and_decays_when_stalled() {
        let mut rate = TransferRate::new(&DownloadState::default());
        let t0 = Instant::now();
        // Starting with 0 bytes transferred reports no speed yet.
        assert_eq!(rate.observe(&active_state(1, 0), t0), None);
        // 2 MB in 1s -> 2 MB/s (after min span floor on first sample).
        assert_eq!(
            rate.observe(&active_state(1, 2_000_000), t0 + Duration::from_secs(1)),
            Some(4_000_000)
        );
        // Another 4 MB in the next 1s -> 6 MB over 1s = 6 MB/s.
        assert_eq!(
            rate.observe(&active_state(1, 6_000_000), t0 + Duration::from_secs(2)),
            Some(6_000_000)
        );
        // Stalled past the rolling window -> decays back to None.
        assert_eq!(
            rate.observe(&active_state(1, 6_000_000), t0 + Duration::from_secs(7)),
            None
        );
        // Returning to idle clears state.
        assert_eq!(
            rate.observe(
                &DownloadState {
                    batch_id: 1,
                    ..Default::default()
                },
                t0 + Duration::from_secs(8)
            ),
            None
        );
    }

    #[test]
    fn transfer_rate_does_not_recount_bytes_across_library_switch_or_pause() {
        let t0 = Instant::now();
        // Library opens mid-batch with 50 MB already transferred: no spike.
        let mid_batch = active_state(3, 50_000_000);
        let mut rate = TransferRate::new(&mid_batch);
        assert_eq!(rate.observe(&mid_batch, t0), None);
        // 1 MB new traffic arrives.
        assert!(
            rate.observe(&active_state(3, 51_000_000), t0 + Duration::from_secs(1))
                .is_some()
        );

        // Paused on full disk, then resumed on the same batch: no spike from prior 51 MB.
        let mut paused = active_state(3, 51_000_000);
        paused.paused = Some("disk full".to_owned());
        assert_eq!(rate.observe(&paused, t0 + Duration::from_secs(2)), None);
        assert_eq!(
            rate.observe(&active_state(3, 51_000_000), t0 + Duration::from_secs(3)),
            None
        );
        // New batch starts without observing idle in between (higher total than before): counted cleanly.
        assert!(
            rate.observe(&active_state(4, 60_000_000), t0 + Duration::from_secs(4))
                .is_some()
        );
    }

    #[tokio::test]
    async fn verified_artwork_thumbnails_are_staged_until_finish_and_cleaned_on_abandon() {
        use crate::store::library_storage::{ArtworkImageFormat, ArtworkThumbnailSpec};

        struct TestPaths(PathBuf);
        impl LibraryStorageService for TestPaths {
            fn artwork_thumbnail_specs(&self) -> Vec<ArtworkThumbnailSpec> {
                vec![
                    ArtworkThumbnailSpec {
                        edge_px: 16,
                        format: ArtworkImageFormat::Jpeg,
                    },
                    ArtworkThumbnailSpec {
                        edge_px: 8,
                        format: ArtworkImageFormat::Png,
                    },
                ]
            }
            fn audio_path(&self, blob_id: &BlobId, ext: Option<&str>) -> PathBuf {
                self.0
                    .join("audio")
                    .join(format!("{blob_id}.{}", ext.unwrap_or("bin")))
            }
            fn artwork_original_path(&self, blob_id: &BlobId, ext: Option<&str>) -> PathBuf {
                self.0
                    .join("artwork/original")
                    .join(format!("{blob_id}.{}", ext.unwrap_or("bin")))
            }
            fn artwork_thumbnail_path(
                &self,
                blob_id: &BlobId,
                spec: ArtworkThumbnailSpec,
            ) -> PathBuf {
                self.0
                    .join(format!("artwork/thumb/{}", spec.edge_px))
                    .join(format!("{blob_id}.{}", spec.format.extension()))
            }
        }

        let dir = tempfile::tempdir().unwrap();
        let files_root = dir.path().join("files");
        let files = Storage::open(&dir.path().join("storage.db"), &files_root)
            .await
            .unwrap();
        let paths: Arc<dyn LibraryStorageService> = Arc::new(TestPaths(files_root));
        let (changes, mut sent) = broadcast::channel(8);
        let store = AppStore {
            files: files.clone(),
            paths: Arc::clone(&paths),
            changes,
            pending: Arc::new(Mutex::new(HashSet::new())),
            verified: Arc::new(Mutex::new(HashMap::new())),
        };

        let mut png = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(
            32,
            32,
            image::Rgb([10, 20, 30]),
        ))
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
        let bytes = png.into_inner();
        let blob = BlobId(*blake3::hash(&bytes).as_bytes());
        let orig = paths.artwork_original_path(&blob, Some("png"));
        std::fs::create_dir_all(orig.parent().unwrap()).unwrap();
        std::fs::write(&orig, &bytes).unwrap();
        files
            .claim_many(&[StoredFile {
                blob,
                path: orig.clone(),
                status: Status::Downloading,
                size: bytes.len() as u64,
                image: None,
            }])
            .await
            .unwrap();
        let row = InProgress {
            blob,
            kind: FileKind::Artwork,
            path: orig.clone(),
            size: bytes.len() as u64,
        };

        // Verify stages `.part` files without publishing final thumbnails.
        assert!(store.verify(&row).await);
        let specs = paths.artwork_thumbnail_specs();
        assert!(!specs.is_empty());
        for spec in &specs {
            let thumb = paths.artwork_thumbnail_path(&blob, *spec);
            assert!(!thumb.exists(), "thumbnail published before settlement");
            assert!(
                partial_thumbnail_path(&thumb).exists(),
                "staged thumbnail missing after verify"
            );
        }

        // Abandoning (as `cancel_all` / `pause` does via `abandon_stopped`)
        // removes the original, the row, and every staged `.part` file.
        store.abandon(blob, FileKind::Artwork).await;
        // A cover's row changes are sent like audio's: the views follow them.
        assert_eq!(sent.try_recv().unwrap(), RowChange::Abandoned(blob));
        assert!(!orig.exists());
        assert!(files.get(blob).await.unwrap().is_none());
        for spec in &specs {
            let thumb = paths.artwork_thumbnail_path(&blob, *spec);
            assert!(!thumb.exists());
            assert!(!partial_thumbnail_path(&thumb).exists());
        }

        // Re-downloading and finishing publishes the thumbnails cleanly.
        std::fs::write(&orig, &bytes).unwrap();
        files
            .claim_many(&[StoredFile {
                blob,
                path: orig.clone(),
                status: Status::Downloading,
                size: bytes.len() as u64,
                image: None,
            }])
            .await
            .unwrap();
        assert!(store.verify(&row).await);
        store.finish_many(&[row]).await.unwrap();
        assert_eq!(
            sent.try_recv().unwrap(),
            RowChange::Finished(blob, FileKind::Artwork)
        );
        for spec in &specs {
            let thumb = paths.artwork_thumbnail_path(&blob, *spec);
            assert!(thumb.exists(), "thumbnail not published on finish_many");
            assert!(!partial_thumbnail_path(&thumb).exists());
        }
    }
}
