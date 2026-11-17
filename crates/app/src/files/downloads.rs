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
//!   the UI reads before asking ([`plan_download`], [`plan_removal`]).

use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use tape_catalog::{CollectionKind, FileRole};
use tape_core::TrackFilter;
use tape_core::ops::BlobId;
use tape_downloader::Downloader;
use tape_network::PeerId;
use tape_network::lan::LanNetwork;
use tape_storage::{Status, Storage, StoredFile};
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
use crate::store::library::write_artwork_thumbnails;
use crate::{
    AppError, AppResult, DownloadPlan, DownloadScope, DownloadsViewModel, FailedFile, Library,
    LibraryStorageService, RemovalPlan, RunningFile, StorageViewModel,
};

/// Covers larger than this get no thumbnails (they would be read whole
/// into memory and decoded); the original is shown instead.
const MAX_THUMBNAIL_SOURCE: u64 = 32 << 20;

/// The downloads are shown at most this often: bytes arrive far more often.
const PUBLISH_EVERY: Duration = Duration::from_millis(250);

/// This session's failed downloads, by blob: rows show them.
pub(crate) type Failures = HashMap<BlobId, String>;

/// What this device serves: the files of the open library it has.
pub(crate) struct AppShelf {
    pub(crate) library: Library,
    pub(crate) peers: Arc<AppPeers>,
}

impl Shelf for AppShelf {
    fn library(&self) -> String {
        self.library.info.library_id.clone()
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

/// What a download did to its `downloading` row of the device storage.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RowChange {
    /// The row was claimed: the file is being downloaded.
    Began,
    /// The file arrived and was checked: it is present.
    Finished,
    /// The download ended without the file being taken in (failed,
    /// cancelled, or the file came from elsewhere meanwhile).
    Abandoned,
}

/// Each change of a `downloading` row, as it happens; nobody listening
/// (no library open) is fine.
pub(crate) type RowChanges = broadcast::Sender<(BlobId, RowChange)>;

/// Downloads go to the app's folders, recorded in the device storage. One
/// for the device: the files and their rows are the device's, whichever
/// library asked for them.
pub(crate) struct AppStore {
    pub(crate) files: Storage,
    pub(crate) paths: Arc<dyn LibraryStorageService>,
    /// Told of each row change: the open library follows them.
    pub(crate) changes: RowChanges,
}

impl AppStore {
    fn path(&self, blob: BlobId, kind: FileKind, extension: Option<&str>) -> PathBuf {
        match kind {
            FileKind::Audio => self.paths.audio_path(&blob, extension),
            FileKind::Artwork => self.paths.artwork_original_path(&blob, extension),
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
            && let Err(error) = write_artwork_thumbnails(&*self.paths, &blob, &bytes).await
        {
            log::warn!("no thumbnails for a downloaded cover: {error}");
        }
    }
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

    fn begin<'a>(
        &'a self,
        wanted: &'a Wanted,
        path: &'a Path,
    ) -> TransferFuture<'a, Result<bool, String>> {
        Box::pin(async move {
            let file = StoredFile {
                blob: wanted.blob,
                path: path.to_owned(),
                status: Status::Downloading,
                size: wanted.size,
            };
            let claimed = self
                .files
                .claim(&file)
                .await
                .map_err(|error| error.to_string())?;
            if claimed {
                let _ = self.changes.send((wanted.blob, RowChange::Began));
            }
            Ok(claimed)
        })
    }

    fn finish<'a>(
        &'a self,
        blob: BlobId,
        path: &'a Path,
    ) -> TransferFuture<'a, Result<(), String>> {
        Box::pin(async move {
            let finished = self
                .files
                .finish_download(blob, path)
                .await
                .map_err(|error| error.to_string())?;
            if finished {
                self.make_thumbnails(blob, path).await;
                let _ = self.changes.send((blob, RowChange::Finished));
            } else {
                // Its row went elsewhere meanwhile (the file was imported):
                // this copy is nobody's.
                let _ = self.changes.send((blob, RowChange::Abandoned));
                let _ = tokio::fs::remove_file(path).await;
            }
            Ok(())
        })
    }

    fn abandon(&self, blob: BlobId) -> TransferFuture<'_, ()> {
        Box::pin(async move {
            match self.files.abandon_download(blob).await {
                Ok(Some(path)) => {
                    let _ = tokio::fs::remove_file(path).await;
                }
                Ok(None) => {}
                Err(error) => log::warn!("cannot abandon a download: {error}"),
            }
            let _ = self.changes.send((blob, RowChange::Abandoned));
        })
    }

    fn downloading(&self, blob: BlobId) -> TransferFuture<'_, Option<InProgress>> {
        Box::pin(async move {
            let file = self.files.get(blob).await.ok()??;
            (file.status == Status::Downloading).then(|| in_progress(file))
        })
    }

    fn in_progress(&self) -> TransferFuture<'_, Vec<InProgress>> {
        Box::pin(async move {
            self.files
                .with_status(Status::Downloading)
                .await
                .unwrap_or_default()
                .into_iter()
                .map(in_progress)
                .collect()
        })
    }
}

fn in_progress(file: StoredFile) -> InProgress {
    InProgress {
        blob: file.blob,
        path: file.path,
        size: file.size,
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
            library: state.library.info.library_id.clone(),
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
        }),
    )
}

/// A library opens: its `downloading` table is set from the device storage
/// before its first view; what was being downloaded when it was last open
/// may have ended since (another library was open, or the app was killed).
/// Subscribed to the row changes first, so that none is missed between the
/// read and [`start_marks`]: one already in the table is applied again,
/// to no effect.
pub(crate) async fn open_downloading(
    library: &Library,
    changes: &RowChanges,
) -> broadcast::Receiver<(BlobId, RowChange)> {
    let receiver = changes.subscribe();
    reconcile_downloading(library).await;
    receiver
}

/// The library's `downloading` table says what the device storage says.
async fn reconcile_downloading(library: &Library) {
    let downloading: Vec<BlobId> = match library.files.with_status(Status::Downloading).await {
        Ok(rows) => rows.into_iter().map(|row| row.blob).collect(),
        Err(error) => {
            log::warn!("cannot read the downloads: {error}");
            Vec::new()
        }
    };
    if let Err(error) = library.catalog.set_downloading(&downloading).await {
        log::warn!("cannot record the downloads in the library: {error:?}");
    }
}

/// For as long as the session lives, the library's `downloading` table
/// follows the row changes, one statement each; if some were missed
/// (lagged), it is set from the device storage again. The views are read
/// again after each write: the downloads' own refresh may have come first.
pub(crate) fn start_marks(
    state: &AppState,
    mut changes: broadcast::Receiver<(BlobId, RowChange)>,
    runtime: &Handle,
) {
    let shown = state.clone();
    state.spawn_session_task(runtime, async move {
        loop {
            match changes.recv().await {
                Ok((blob, change)) => {
                    let catalog = &shown.library.catalog;
                    let began = change == RowChange::Began;
                    if let Err(error) = catalog.mark_downloading(&blob, began).await {
                        log::warn!("cannot record a download in the library: {error:?}");
                    }
                }
                Err(RecvError::Lagged(_)) => reconcile_downloading(&shown.library).await,
                Err(RecvError::Closed) => return,
            }
            shown.data_changed();
        }
    });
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
        let mut titles = Titles::default();
        loop {
            let mut current = progress.borrow_and_update().clone();
            // Before publishing: the names are read from the node it updates.
            for failure in &mut current.failures {
                failure.reason = shown.with_device_names(&failure.reason);
            }
            titles.look_up(&shown.library, &current).await;
            shown.publish_downloads(|view| show(view, &current, &titles));
            if let Some((reason, count)) = alerts.observe(&current, Instant::now()) {
                shown.notifications.download_error(reason, count);
            }
            // Files changed: what the screen shows of them is read again.
            if current.generation != generation {
                generation = current.generation;
                shown.data_changed();
            }
            tokio::time::sleep(PUBLISH_EVERY).await;
            if progress.changed().await.is_err() {
                break;
            }
        }
    });
}

/// The titles of the files shown (running or failed), looked up once each.
#[derive(Default)]
struct Titles(HashMap<BlobId, String>);

impl Titles {
    async fn look_up(&mut self, library: &Library, state: &DownloadState) {
        let shown: Vec<BlobId> = (state.running.keys().copied())
            .chain(state.failures.iter().map(|failure| failure.blob))
            .collect();
        self.0.retain(|blob, _| shown.contains(blob));
        let unknown: Vec<BlobId> = (shown.iter())
            .filter(|blob| !self.0.contains_key(blob))
            .copied()
            .collect();
        if unknown.is_empty() {
            return;
        }
        let found = library
            .catalog
            .file_titles(&unknown)
            .await
            .unwrap_or_default();
        for blob in &unknown {
            let title = found
                .get(blob)
                .cloned()
                .unwrap_or_else(|| "Unknown file".to_owned());
            self.0.insert(*blob, title);
        }
    }

    fn of(&self, blob: &BlobId) -> String {
        self.0.get(blob).cloned().unwrap_or_default()
    }
}

fn show(view: &mut DownloadsViewModel, state: &DownloadState, titles: &Titles) {
    view.active = !state.is_idle() || !state.failures.is_empty();
    view.remaining = state.remaining;
    view.remaining_bytes = state.remaining_bytes;
    view.done = state.done;
    view.done_bytes = state.done_bytes;
    view.running = (state.running.iter())
        .map(|(blob, (received, size))| RunningFile {
            blob: *blob,
            title: titles.of(blob),
            received: *received,
            size: *size,
        })
        .collect();
    view.running
        .sort_by(|a, b| (&a.title, &a.blob).cmp(&(&b.title, &b.blob)));
    view.failures = (state.failures.iter())
        .map(|failure| FailedFile {
            blob: failure.blob,
            title: titles.of(&failure.blob),
            reason: failure.reason.clone(),
        })
        .collect();
    view.paused = state.paused.clone();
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
        DownloadScope::File(blob) => TrackFilter::Files(vec![*blob]),
        DownloadScope::Album(album) => TrackFilter::album(album.clone()),
        DownloadScope::Artist(artist) => TrackFilter::artist(artist.clone()),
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
    // The files this device has are reported first, network or not.
    if crate::files::reports::report_present(&state.library, audio.clone()).await > 0 {
        state.data_changed();
    }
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
    state.publish_downloads(|view| view.message = message);
    if queued == 0 {
        // No file will change: show the files just found missing now.
        state.data_changed();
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
fn free_space(library: &Library) -> Option<u64> {
    fs4::available_space(files_folder(library)?).ok()
}

/// The nearest existing folder of where downloaded audio files go.
fn files_folder(library: &Library) -> Option<PathBuf> {
    let probe = library.storage.audio_path(&BlobId([0; 32]), None);
    let folder = probe.ancestors().skip(1).find(|folder| folder.exists())?;
    Some(folder.to_owned())
}

fn wanted_files(files: Vec<tape_catalog::NeededFile>) -> Vec<Wanted> {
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
        library: state.library.info.library_id.clone(),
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

pub(crate) async fn cancel_all(state: &AppState) {
    if let Some(network) = &state.device.network {
        network.downloads.cancel_all().await;
    }
}

pub(crate) fn clear_failures(state: &AppState) {
    if let Some(network) = &state.device.network {
        network.downloads.clear_failures();
    }
}

/// What downloading `scope` would fetch: the tracks whose file is neither
/// here nor coming, and the space left.
pub(crate) async fn plan_download(
    state: &AppState,
    scope: &DownloadScope,
) -> AppResult<DownloadPlan> {
    let (tracks, bytes) = state
        .library
        .catalog
        .to_download(&scope_filter(scope))
        .await?;
    Ok(DownloadPlan {
        tracks,
        bytes,
        free_bytes: free_space(&state.library),
    })
}

/// What `DeleteFiles` of `scope` would delete, from what this device
/// reported having.
pub(crate) async fn plan_removal(
    state: &AppState,
    scope: &DownloadScope,
) -> AppResult<RemovalPlan> {
    let catalog = &state.library.catalog;
    let filter = scope_filter(scope);
    let files = catalog.collection_files(&filter).await?;
    let last_copies = catalog.last_copies(&filter).await?;
    let mut playing = crate::files::cleanup::playing(state);
    if let Some(track) = &playing {
        let in_scope = TrackFilter::and(vec![filter, TrackFilter::id(track.clone())]);
        let here = catalog.collection_files(&in_scope).await?;
        if here.local == 0 {
            playing = None;
        }
    }
    Ok(RemovalPlan {
        scope_tracks: files.tracks,
        tracks: files.local,
        bytes: files.local_bytes,
        last_copies,
        playing,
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
