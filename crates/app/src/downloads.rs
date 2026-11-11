//! Downloading files from other devices, on demand (ADR 0005): the app's
//! side of `tape-transfer`.
//!
//! - [`AppShelf`]: what this device serves to ticket holders: the files the
//!   open library uses that the device storage has.
//! - [`AppStore`]: the device storage as downloads need it; files go to the
//!   app's folders. It also keeps the open library's `downloading` table
//!   ([`OpenCatalog`]).
//! - [`MemberSources`]: the members of the open library, and where they are.
//! - The downloader is the platform's ([`tape_downloader::platform`]): the
//!   app does not know which.
//! - [`start_downloads`]: per library session: fills the `downloading`
//!   table, and publishes the downloads' state as it changes.
//! - The commands ([`download`], [`cancel`], [`cancel_all`]) and the plans
//!   the UI reads before asking ([`plan_download`], [`plan_removal`]).

use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tape_catalog::{Catalog, CollectionKind, FileRole};
use tape_core::ops::BlobId;
use tape_core::{BlobId as BlobText, TrackFilter};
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

use crate::managers::library::write_artwork_thumbnails;
use crate::modes::app::AppState;
use crate::sync::AppPeers;
use crate::{
    AppCommand, AppError, AppResult, CommandSender, DownloadPlan, DownloadScope,
    DownloadsViewModel, FailedFile, Library, LibraryStorageService, RemovalPlan, RunningFile,
    StorageViewModel,
};

/// Covers larger than this get no thumbnails (they would be read whole
/// into memory and decoded); the original is shown instead.
const MAX_THUMBNAIL_SOURCE: u64 = 32 << 20;

/// The downloads are shown at most this often: bytes arrive far more often.
const PUBLISH_EVERY: Duration = Duration::from_millis(250);

/// This session's failed downloads, by blob: rows show them.
pub(crate) type Failures = HashMap<BlobText, String>;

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
            let texts: Vec<BlobText> = blobs.iter().map(|blob| BlobText::from(*blob)).collect();
            let Ok(used) = self.library.catalog.used_among(&texts).await else {
                return Vec::new();
            };
            let Ok(local) = self.library.local_files(texts.iter()).await else {
                return Vec::new();
            };
            blobs
                .into_iter()
                .filter(|blob| used.contains(&BlobText::from(*blob)))
                .filter_map(|blob| {
                    let path = local.path(Some(&BlobText::from(blob)))?;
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

/// The open library's catalog, whose `downloading` table follows the
/// device's downloads while it is open (ADR 0005). `None` while no library
/// is open: the next one fills its table from the device storage.
#[derive(Clone, Default)]
pub(crate) struct OpenCatalog(Arc<Mutex<Option<Catalog>>>);

impl OpenCatalog {
    fn get(&self) -> Option<Catalog> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn set(&self, catalog: Option<Catalog>) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = catalog;
    }
}

/// Downloads go to the app's folders, recorded in the device storage. One
/// for the device: the files and their rows are the device's, whichever
/// library asked for them.
pub(crate) struct AppStore {
    pub(crate) files: Storage,
    pub(crate) paths: Arc<dyn LibraryStorageService>,
    /// Told of each file that arrived, for the open library to report.
    pub(crate) finished: broadcast::Sender<BlobId>,
    pub(crate) open: OpenCatalog,
}

impl AppStore {
    fn path(&self, blob: BlobId, kind: FileKind, extension: Option<&str>) -> PathBuf {
        let blob = BlobText::from(blob);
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
            && let Err(error) =
                write_artwork_thumbnails(&*self.paths, &BlobText::from(blob), &bytes).await
        {
            eprintln!(
                "[tape-app] no thumbnails for a downloaded cover: {}",
                error.message
            );
        }
    }

    /// The open library's `downloading` table follows the storage's rows.
    async fn mark(&self, blob: BlobId, downloading: bool) {
        let Some(catalog) = self.open.get() else {
            return;
        };
        if let Err(error) = catalog
            .mark_downloading(&BlobText::from(blob), downloading)
            .await
        {
            eprintln!("[tape-app] cannot record a download in the library: {error:?}");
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
                self.mark(wanted.blob, true).await;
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
            self.mark(blob, false).await;
            if finished {
                self.make_thumbnails(blob, path).await;
                // Nobody listening (no library open) is fine.
                let _ = self.finished.send(blob);
            } else {
                // Its row went elsewhere meanwhile (the file was imported):
                // this copy is nobody's.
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
                Err(error) => eprintln!("[tape-app] cannot abandon a download: {error}"),
            }
            self.mark(blob, false).await;
        })
    }

    fn downloading(&self, blob: BlobId) -> TransferFuture<'_, Option<InProgress>> {
        Box::pin(async move {
            let file = self.files.get(blob).await.ok()??;
            (file.status == Status::Downloading).then_some(InProgress {
                blob: file.blob,
                path: file.path,
                size: file.size,
            })
        })
    }

    fn in_progress(&self) -> TransferFuture<'_, Vec<InProgress>> {
        Box::pin(async move {
            self.files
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
    pub(crate) peers: Arc<AppPeers>,
}

impl Sources for MemberSources {
    fn library(&self) -> String {
        self.peers.library().unwrap_or_default()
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
}

/// The device's downloads, for as long as the app runs: one downloader,
/// whichever library is open. Must be called within the runtime.
pub(crate) fn start_device_downloads(
    lan: &Arc<LanNetwork>,
    peers: &Arc<AppPeers>,
    files: Storage,
    paths: Arc<dyn LibraryStorageService>,
    finished: broadcast::Sender<BlobId>,
    open: OpenCatalog,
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
            finished,
            open,
        }),
        Arc::new(MemberSources {
            peers: Arc::clone(peers),
        }),
    )
}

/// A library opens: its `downloading` table is filled from the device
/// storage, then kept by the downloads ([`AppStore`]). What was being
/// downloaded when it was last open may have ended since (another library
/// was open, or the app was killed). The downloads are told first, so that
/// no change is missed in between.
pub(crate) async fn open_downloading(library: &Library, open: &OpenCatalog) {
    open.set(Some(library.catalog.clone()));
    let downloading: Vec<BlobText> = match library.files.with_status(Status::Downloading).await {
        Ok(rows) => rows
            .into_iter()
            .map(|row| BlobText::from(row.blob))
            .collect(),
        Err(error) => {
            eprintln!("[tape-app] cannot read the downloads: {error}");
            Vec::new()
        }
    };
    if let Err(error) = library.catalog.set_downloading(&downloading).await {
        eprintln!("[tape-app] cannot record the downloads in the library: {error:?}");
    }
}

/// The open library's part: serve its files to ticket holders, ask its
/// members for files, and show the device's downloads.
pub(crate) fn start_downloads(
    state: &AppState,
    runtime: &Handle,
    commands: CommandSender<AppCommand>,
) {
    let (Some(lan), Some(downloads)) =
        (state.network.lan.clone(), state.network.downloads.as_ref())
    else {
        return;
    };
    let peers = Arc::clone(&state.network.peers);
    peers.set_library(&state.library.info.library_id);
    {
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
        // own), and its table is no longer kept.
        let serving = StopServing {
            lan: Arc::clone(&lan),
            tickets,
            open: state.network.open_catalog.clone(),
            _server: server,
        };
        state.spawn_session_task(runtime, async move {
            let _serving = serving;
            std::future::pending::<()>().await
        });
    }
    let mut progress = downloads.state();
    let shown = state.clone();
    let mut alerts = crate::notifications::DownloadAlerts::existing(&progress.borrow());
    state.spawn_session_task(runtime, async move {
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
                let _ = commands.dispatch(AppCommand::RefreshLibrary);
            }
            tokio::time::sleep(PUBLISH_EVERY).await;
            if progress.changed().await.is_err() {
                break;
            }
        }
    });
}

struct StopServing {
    lan: Arc<LanNetwork>,
    tickets: Arc<dyn tape_network::files::Tickets>,
    open: OpenCatalog,
    _server: crate::sync::AbortOnDrop,
}

impl Drop for StopServing {
    fn drop(&mut self) {
        self.lan.withdraw_tickets(&self.tickets);
        self.open.set(None);
    }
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
        let unknown: Vec<BlobText> = (shown.iter())
            .filter(|blob| !self.0.contains_key(blob))
            .map(|blob| BlobText::from(*blob))
            .collect();
        if unknown.is_empty() {
            return;
        }
        let found = library
            .catalog
            .file_titles(&unknown)
            .await
            .unwrap_or_default();
        for blob in unknown {
            let title = found.get(&blob).cloned();
            if let Ok(blob) = BlobId::try_from(&blob) {
                self.0
                    .insert(blob, title.unwrap_or_else(|| "Unknown file".to_owned()));
            }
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
            blob: BlobText::from(*blob),
            title: titles.of(blob),
            received: *received,
            size: *size,
        })
        .collect();
    view.running
        .sort_by(|a, b| (&a.title, &a.blob.0).cmp(&(&b.title, &b.blob.0)));
    view.failures = (state.failures.iter())
        .map(|failure| FailedFile {
            blob: BlobText::from(failure.blob),
            title: titles.of(&failure.blob),
            reason: failure.reason.clone(),
        })
        .collect();
    view.paused = state.paused.clone();
}

/// This session's failed downloads, for rows.
pub(crate) fn failures(state: &AppState) -> Failures {
    let Some(downloads) = &state.network.downloads else {
        return Failures::new();
    };
    let current = downloads.state().borrow().failures.clone();
    current
        .into_iter()
        .map(|failure| {
            let reason = state.with_device_names(&failure.reason);
            (BlobText::from(failure.blob), reason)
        })
        .collect()
}

/// The tracks of a scope.
pub(crate) fn scope_filter(scope: &DownloadScope) -> TrackFilter {
    match scope {
        DownloadScope::Track(track) => TrackFilter::id(track.clone()),
        DownloadScope::Tracks(tracks) => TrackFilter::Ids(tracks.clone()),
        DownloadScope::File(blob) => TrackFilter::Files(vec![blob.clone()]),
        DownloadScope::Album(album) => TrackFilter::album(album.clone()),
        DownloadScope::Artist(artist) => TrackFilter::artist(artist.clone()),
        DownloadScope::Tag(tag) => TrackFilter::HasTag(tag.clone()),
        DownloadScope::Library => TrackFilter::All,
    }
}

/// Download the files of `scope` this device does not have.
pub(crate) async fn download(state: &AppState, scope: DownloadScope) -> AppResult<()> {
    let result = download_inner(state, scope).await;
    if let Err(error) = &result {
        state.notifications.download_error(error.message.clone(), 1);
    }
    result
}

async fn download_inner(state: &AppState, scope: DownloadScope) -> AppResult<()> {
    let filter = scope_filter(&scope);
    let needed = state
        .library
        .catalog
        .files(filter.clone())
        .await
        .map_err(catalog_error)?;
    let audio: Vec<BlobText> = needed
        .iter()
        .filter(|file| file.role == FileRole::Audio)
        .map(|file| file.blob_id.clone())
        .collect();
    // The files this device has are reported first, network or not.
    if crate::file_reports::report_present(&state.library, audio.clone()).await > 0 {
        crate::controllers::app::catalog::refresh(state).await?;
    }
    let downloads = state
        .network
        .downloads
        .as_ref()
        .ok_or_else(|| AppError::new("downloading needs the network, which is off"))?;
    // One track asked for alone: its file, gone missing, is fetched again.
    if matches!(scope, DownloadScope::Track(_)) {
        forget_missing(&state.library.files, &audio).await;
    }
    let (_, needed_bytes) = state
        .library
        .catalog
        .to_download(&filter)
        .await
        .map_err(catalog_error)?;
    if let Some(free) = free_space(&state.library)
        && needed_bytes > free
    {
        return Err(AppError::new(format!(
            "Not enough space on this device: {} MB to download, {} MB free",
            needed_bytes / 1_000_000,
            free / 1_000_000
        )));
    }
    let queued = downloads.request(wanted_files(needed)).await;
    let message = (queued == 0).then(|| "Nothing to download".to_owned());
    state.publish_downloads(|view| view.message = message);
    if queued == 0 {
        // No file will change: show the files just found missing now.
        crate::controllers::app::catalog::refresh(state).await?;
    }
    Ok(())
}

/// The rows of these files that say `Missing`, unless the file is back:
/// forgotten, so that they are downloaded.
async fn forget_missing(files: &Storage, blobs: &[BlobText]) {
    for blob in blobs {
        let Ok(blob) = BlobId::try_from(blob) else {
            continue;
        };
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
            eprintln!("[tape-app] cannot forget a missing file: {error}");
        }
    }
}

/// The space left where downloaded files go, if it can be read.
fn free_space(library: &Library) -> Option<u64> {
    fs4::available_space(files_folder(library)?).ok()
}

/// The nearest existing folder of where downloaded audio files go.
fn files_folder(library: &Library) -> Option<PathBuf> {
    let probe = library.storage.audio_path(&BlobText("probe".into()), None);
    let folder = probe.ancestors().skip(1).find(|folder| folder.exists())?;
    Some(folder.to_owned())
}

fn wanted_files(files: Vec<tape_catalog::NeededFile>) -> Vec<Wanted> {
    files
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
        .collect()
}

/// Download every cover this device does not have, for a library just
/// joined (ADR 0005, section 1). Not a user command: no message, no error
/// shown. Only queues; the downloads go on in the background.
pub(crate) async fn download_covers(state: &AppState) -> AppResult<()> {
    let Some(downloads) = state.network.downloads.as_ref() else {
        return Ok(());
    };
    let covers = state
        .library
        .catalog
        .files(TrackFilter::All)
        .await
        .map_err(catalog_error)?
        .into_iter()
        .filter(|file| file.role == FileRole::Cover)
        .collect();
    downloads.request(wanted_files(covers)).await;
    Ok(())
}

/// Stop downloading the scope's files, audio and covers.
pub(crate) async fn cancel(state: &AppState, scope: &DownloadScope) -> AppResult<()> {
    let Some(downloads) = &state.network.downloads else {
        return Ok(());
    };
    let files = (state.library.catalog.files(scope_filter(scope)).await).map_err(catalog_error)?;
    let blobs = (files.iter())
        .filter_map(|file| BlobId::try_from(&file.blob_id).ok())
        .collect();
    downloads.cancel(blobs).await;
    Ok(())
}

pub(crate) async fn cancel_all(state: &AppState) -> AppResult<()> {
    if let Some(downloads) = &state.network.downloads {
        downloads.cancel_all().await;
    }
    Ok(())
}

pub(crate) fn clear_failures(state: &AppState) -> AppResult<()> {
    if let Some(downloads) = &state.network.downloads {
        downloads.clear_failures();
    }
    Ok(())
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
        .await
        .map_err(catalog_error)?;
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
    let files = catalog
        .collection_files(&filter)
        .await
        .map_err(catalog_error)?;
    let last_copies = catalog.last_copies(&filter).await.map_err(catalog_error)?;
    let mut playing = crate::file_cleanup::playing(state);
    if let Some(track) = &playing {
        let in_scope = TrackFilter::and(vec![filter, TrackFilter::id(track.clone())]);
        let here = catalog
            .collection_files(&in_scope)
            .await
            .map_err(catalog_error)?;
        if here.local == 0 {
            playing = None;
        }
    }
    Ok(RemovalPlan {
        tracks: files.local,
        bytes: files.local_bytes,
        last_copies,
        playing,
    })
}

/// What the library has on this device, by `kind`, and the disk's space.
pub(crate) async fn storage(state: &AppState, kind: CollectionKind) -> AppResult<StorageViewModel> {
    let catalog = &state.library.catalog;
    let library = (catalog.collection_files(&TrackFilter::All).await).map_err(catalog_error)?;
    let collections = (catalog.stored_collections(kind).await).map_err(catalog_error)?;
    let folder = files_folder(&state.library);
    Ok(StorageViewModel {
        library,
        free_bytes: folder.as_ref().and_then(|f| fs4::available_space(f).ok()),
        total_bytes: folder.as_ref().and_then(|f| fs4::total_space(f).ok()),
        collections,
    })
}

fn catalog_error(error: tape_catalog::CatalogError) -> AppError {
    AppError::new(format!("catalog error: {error:?}"))
}
