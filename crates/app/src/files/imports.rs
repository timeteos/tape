//! Importing (ADR 0006, sections 4 to 6): a background task of the
//! library session that nothing waits for.
//!
//! One import at a time; another one asked for waits its turn. Each file
//! is prepared by the device's [`Importer`] in a `spawn_blocking` of its
//! own, a few at a time. The copies are moved into place as they come, and
//! their tracks join the arrivals (`crate::files::arrivals`), which the
//! import writes when they are due: the tracks appear in the library while
//! the import runs.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use tape_core::import::{ArtistImage, ArtistImageKind, file_name};
use tape_core::ops::{ArtistValue, BlobId, Cover, OperationKind, TagValue};
use tape_core::{ArtistId, ArtistQuery, Placement, TagQuery};
use tape_storage::{ImportedSource, Status, StoredFile};
use tokio::runtime::Handle;
use tokio::sync::{Notify, mpsc, oneshot};
use tokio::task::JoinSet;

use crate::files::importer::{ImportError, Importer, Prepared, PreparedFile, Source};
use crate::state::app::AppState;
use crate::store::library::{image_size_of, write_artwork_thumbnails};
use crate::store::library_storage::LibraryStorageService;
use crate::{
    AppError, AppResult, ImportCommand, ImportProgressPhase, ImportProgressViewModel, Library,
};

/// The progress is shown at most this often.
const SHOW_EVERY: Duration = Duration::from_millis(100);
/// How long to wait for a file from another device before writing the tracks
/// that are here.
const RECEIVED_WAIT: Duration = Duration::from_millis(250);
/// Problems kept to show, per import.
const MAX_PROBLEMS: usize = 100;

/// The imports asked for in this session.
#[derive(Default)]
pub(crate) struct ImportQueue {
    waiting: Mutex<Waiting>,
    wake: Notify,
}

#[derive(Default)]
struct Waiting {
    paths: VecDeque<Batch>,
    /// The flag of the import running, if any.
    running: Option<Arc<AtomicBool>>,
}

enum Batch {
    /// Files of the user, left as they are.
    Paths(Vec<PathBuf>),
    /// Files another device sends (ADR 0019), one after the other.
    Received(Received),
}

struct Received {
    /// Where they arrive. Emptied as they are imported.
    _folder: tempfile::TempDir,
    tracks: usize,
    started: oneshot::Sender<()>,
    files: mpsc::Receiver<ReceivedFile>,
    ended: oneshot::Sender<ReceivedImport>,
}

/// A whole file in the folder given to [`receive`].
pub(crate) enum ReceivedFile {
    Track(PathBuf),
    /// The tag of all the tracks before it, in their order.
    Tag {
        name: String,
        description: Option<String>,
        image: Option<PathBuf>,
    },
}

/// An import fed by the files received. Dropping `files` ends it: the tracks
/// imported stay.
pub(crate) struct ReceivingImport {
    /// The imports asked for before it are over. Fails if it was cancelled.
    pub(crate) started: oneshot::Receiver<()>,
    /// Takes a file once the one before is being imported, so that no more
    /// than two are waiting on the disk.
    pub(crate) files: mpsc::Sender<ReceivedFile>,
    /// Fails if it was cancelled.
    pub(crate) ended: oneshot::Receiver<ReceivedImport>,
}

/// What became of the files received.
pub(crate) struct ReceivedImport {
    /// The tracks in the library, some of them there before.
    pub(crate) kept: usize,
    /// The files that could not be imported.
    pub(crate) failed: usize,
}

impl ImportQueue {
    fn lock(&self) -> std::sync::MutexGuard<'_, Waiting> {
        self.waiting
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Whether an import is running (it writes its arrivals itself).
    pub(crate) fn is_running(&self) -> bool {
        self.lock().running.is_some()
    }

    /// Whether no import runs or waits.
    pub(crate) fn is_idle(&self) -> bool {
        let waiting = self.lock();
        waiting.running.is_none() && waiting.paths.is_empty()
    }
}

/// What the import task needs, apart from the session.
pub(crate) struct ImportService {
    pub(crate) importer: Arc<dyn Importer>,
    /// Where copies are written before they are moved into place: on the
    /// disk of the app's files, emptied when the app starts.
    pub(crate) scratch: PathBuf,
}

/// The session's import task. Does nothing on a device without an
/// importer, which cannot import.
pub(crate) fn start_imports(
    state: &AppState,
    service: Option<Arc<ImportService>>,
    runtime: &Handle,
) {
    state.update_status(|status| status.can_import = service.is_some());
    let Some(service) = service else {
        return;
    };
    let _ = state.decoder.set(Arc::clone(&service.importer));
    // Enabling transfers on a phone must not start a library-wide decode.
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    state.spawn_session_task(
        runtime,
        crate::files::loudness::measure_tracks(state.clone(), Arc::clone(&service.importer)),
    );
    let state_for_task = state.clone();
    state.spawn_session_task(runtime, async move {
        let state = state_for_task;
        loop {
            let next = {
                let mut waiting = state.imports.lock();
                let next = waiting.paths.pop_front();
                waiting.running = next.as_ref().map(|_| Arc::new(AtomicBool::new(false)));
                next.zip(waiting.running.clone())
            };
            match next {
                Some((root, cancelled)) => {
                    run(&state, &service, root, &cancelled).await;
                    state.imports.lock().running = None;
                    state.arrivals.import_ended();
                }
                None => state.imports.wake.notified().await,
            }
        }
    });
}

/// The `ImportPaths` command: import `roots` after the imports already asked
/// for.
pub(crate) fn handle(state: &AppState, command: ImportCommand) -> AppResult<()> {
    match command {
        ImportCommand::ImportPaths(paths) => enqueue(state, Batch::Paths(paths)),
        ImportCommand::CancelImports => {
            cancel(state);
            Ok(())
        }
    }
}

/// Import the files another device sends into `folder`, after the imports
/// already asked for.
pub(crate) fn receive(
    state: &AppState,
    folder: tempfile::TempDir,
    tracks: usize,
) -> AppResult<ReceivingImport> {
    let (start, started) = oneshot::channel();
    let (send, files) = mpsc::channel(1);
    let (end, ended) = oneshot::channel();
    enqueue(
        state,
        Batch::Received(Received {
            _folder: folder,
            tracks,
            started: start,
            files,
            ended: end,
        }),
    )?;
    Ok(ReceivingImport {
        started,
        files: send,
        ended,
    })
}

fn enqueue(state: &AppState, batch: Batch) -> AppResult<()> {
    if !state.status().can_import {
        return Err(AppError::Unavailable(
            "importing is not available on this device",
        ));
    }
    if matches!(&batch, Batch::Paths(roots) if roots.is_empty()) {
        return Ok(());
    }
    let waiting = {
        let mut waiting = state.imports.lock();
        waiting.paths.push_back(batch);
        waiting.paths.len()
    };
    state.imports.wake.notify_one();
    state.update_status(|status| match status.import.as_mut() {
        Some(import)
            if matches!(
                import.phase,
                ImportProgressPhase::Listing | ImportProgressPhase::Importing
            ) =>
        {
            import.waiting = waiting;
        }
        // The previous import's outcome is not this one's.
        _ => status.import = None,
    });
    Ok(())
}

/// The `CancelImports` command: stop the import running and drop those
/// waiting. The files already imported stay.
pub(crate) fn cancel(state: &AppState) {
    let mut waiting = state.imports.lock();
    waiting.paths.clear();
    if let Some(running) = &waiting.running {
        running.store(true, Ordering::Release);
    }
}

/// One import, to its end. Its outcome is in the status view.
async fn run(
    state: &AppState,
    service: &Arc<ImportService>,
    batch: Batch,
    cancelled: &Arc<AtomicBool>,
) {
    let paths = match &batch {
        Batch::Paths(roots) => roots.clone(),
        Batch::Received(_) => Vec::new(),
    };
    log::debug!("importing {} path(s)", paths.len());
    let mut import = Import {
        state: state.clone(),
        progress: ImportProgressViewModel {
            paths,
            phase: ImportProgressPhase::Listing,
            total: None,
            done: 0,
            imported: 0,
            tag_images_imported: 0,
            already_there: 0,
            unsupported: 0,
            failed: 0,
            problems: Vec::new(),
            waiting: state.imports.lock().paths.len(),
        },
        shown: Instant::now(),
        pending: HashSet::new(),
        resolved: HashMap::new(),
        placing: None,
    };
    import.show(true);
    let (mut outcome, ended) = match batch {
        Batch::Paths(roots) => (import.run(service, roots, cancelled).await, None),
        Batch::Received(mut received) => {
            let outcome = import.run_received(service, &mut received, cancelled).await;
            (outcome, Some(received.ended))
        }
    };
    // Failed or not: the tracks of the files placed are written while the
    // files are held.
    let written = import.write().await;
    outcome = outcome.and(written);
    if let Some(ended) = ended
        && outcome.is_ok()
        && !cancelled.load(Ordering::Acquire)
    {
        let progress = &import.progress;
        let _ = ended.send(ReceivedImport {
            kept: progress.imported + progress.already_there,
            failed: progress.failed + progress.unsupported,
        });
    }
    import.progress.phase = if cancelled.load(Ordering::Acquire) {
        ImportProgressPhase::Cancelled
    } else {
        ImportProgressPhase::Finished
    };
    import.progress.waiting = state.imports.lock().paths.len();
    if let Err(error) = outcome {
        log::warn!("import failed: {error}");
        state.publish_last_error(error);
    }
    import.show(true);
    log::debug!(
        "import ended: {} imported, {} already there, {} unsupported, {} failed",
        import.progress.imported,
        import.progress.already_there,
        import.progress.unsupported,
        import.progress.failed
    );
}

struct Import {
    state: AppState,
    progress: ImportProgressViewModel,
    shown: Instant,
    /// The blobs of the tracks in the arrivals, not written yet: a second
    /// source with the same audio is the same track.
    pending: HashSet<BlobId>,
    /// Successfully imported (or cached) source paths for playlist membership.
    resolved: HashMap<PathBuf, BlobId>,
    /// Held from the first file put in place until its track is written
    /// (`Device::unused_files`): no deletion sees a file placed for a track
    /// that is not written yet as unused.
    placing: Option<tokio::sync::OwnedMutexGuard<()>>,
}

impl Import {
    async fn run(
        &mut self,
        service: &Arc<ImportService>,
        roots: Vec<PathBuf>,
        cancelled: &AtomicBool,
    ) -> AppResult<()> {
        let importer = Arc::clone(&service.importer);
        let plan = tokio::task::spawn_blocking(move || importer.scan(&roots))
            .await
            .map_err(|error| AppError::Failed(format!("import: {error}")))?
            .map_err(|error| AppError::Failed(format!("import: {error}")))?;
        self.progress.total = Some(
            plan.sources.len()
                + plan.unsupported.len()
                + plan.problems.len()
                + plan.tag_image_count()
                + plan.artist_images.len(),
        );
        // Counted, not each listed: the preview told them by format, and
        // the list of problems is kept for the files that failed.
        self.progress.unsupported += plan.unsupported.len();
        self.progress.done += plan.unsupported.len();
        for (path, message) in &plan.problems {
            self.problem(Some(path), message, false);
        }
        let sources = plan.sources;
        self.progress.phase = ImportProgressPhase::Importing;
        self.show(true);

        let sources = self.skip_unchanged(sources).await?;
        tokio::fs::create_dir_all(&service.scratch)
            .await
            .map_err(|error| AppError::Failed(format!("import: {error}")))?;

        let mut sources = sources.into_iter();
        let mut running = JoinSet::new();
        loop {
            while running.len() < workers() && !cancelled.load(Ordering::Acquire) {
                let Some(source) = sources.next() else { break };
                let service = Arc::clone(service);
                running.spawn_blocking(move || {
                    let prepared = service.importer.prepare(&source, &service.scratch);
                    (source, prepared)
                });
            }
            let Some(joined) = running.join_next().await else {
                break;
            };
            match joined {
                Ok((source, prepared)) => {
                    self.settle(&source, prepared, true, cancelled).await?;
                }
                Err(error) => self.problem(None, &format!("import: {error}"), false),
            }
            if self.state.arrivals.is_due() {
                self.write().await?;
            }
            self.show(false);
        }
        self.write().await?;
        if !cancelled.load(Ordering::Acquire) {
            let tags = plan
                .playlists
                .into_iter()
                .map(|playlist| {
                    (
                        playlist.name,
                        playlist.tracks,
                        playlist.description,
                        playlist.image,
                    )
                })
                .chain(
                    plan.tag_images
                        .into_iter()
                        .map(|(name, image)| (name, Vec::new(), None, Some(image))),
                );
            self.import_tags(service, tags, cancelled).await?;
            self.import_artist_images(service, plan.artist_images, cancelled)
                .await?;
        }
        Ok(())
    }

    /// The files another device sends, each deleted once it is imported.
    async fn run_received(
        &mut self,
        service: &Arc<ImportService>,
        received: &mut Received,
        cancelled: &AtomicBool,
    ) -> AppResult<()> {
        let failed = |error: std::io::Error| AppError::Failed(format!("import: {error}"));
        self.progress.total = Some(received.tracks);
        self.progress.phase = ImportProgressPhase::Importing;
        self.show(true);
        tokio::fs::create_dir_all(&service.scratch)
            .await
            .map_err(failed)?;
        let (started, _) = oneshot::channel();
        let _ = std::mem::replace(&mut received.started, started).send(());

        let mut order = Vec::new();
        while !cancelled.load(Ordering::Acquire) {
            let file = match tokio::time::timeout(RECEIVED_WAIT, received.files.recv()).await {
                Ok(Some(file)) => file,
                Ok(None) => break,
                // The other device is slower: what is here can be written,
                // which also lets go of the files placed.
                Err(_) if self.placing.is_some() => {
                    self.write().await?;
                    continue;
                }
                Err(_) => continue,
            };
            match file {
                ReceivedFile::Track(path) => {
                    let meta = tokio::fs::metadata(&path).await.map_err(failed)?;
                    let source = Source {
                        size: meta.len(),
                        modified: meta.modified().unwrap_or(SystemTime::UNIX_EPOCH),
                        path: path.clone(),
                        folder_cover: None,
                    };
                    let task = Arc::clone(service);
                    let (source, prepared) = tokio::task::spawn_blocking(move || {
                        let prepared = task.importer.prepare(&source, &task.scratch);
                        (source, prepared)
                    })
                    .await
                    .map_err(|error| AppError::Failed(format!("import: {error}")))?;
                    let _ = tokio::fs::remove_file(&path).await;
                    self.settle(&source, prepared, false, cancelled).await?;
                    order.push(path);
                }
                ReceivedFile::Tag {
                    name,
                    description,
                    image,
                } => {
                    self.write().await?;
                    if image.is_some() {
                        self.progress.total = self.progress.total.map(|total| total + 1);
                    }
                    let tag = (name, std::mem::take(&mut order), description, image);
                    self.import_tags(service, std::iter::once(tag), cancelled)
                        .await?;
                }
            }
            if self.state.arrivals.is_due() {
                self.write().await?;
            }
            self.show(false);
        }
        Ok(())
    }

    /// What preparing `source` gave. `remember` it to skip it next time.
    async fn settle(
        &mut self,
        source: &Source,
        prepared: Result<Prepared, ImportError>,
        remember: bool,
        cancelled: &AtomicBool,
    ) -> AppResult<()> {
        match prepared {
            // Stopped: what was being prepared is dropped.
            Ok(prepared) if cancelled.load(Ordering::Acquire) => discard_all(&prepared).await,
            Ok(prepared) => self.take(source, prepared, remember).await?,
            Err(ImportError::Unsupported(message)) => {
                self.problem(Some(&source.path), &message, true)
            }
            Err(ImportError::Failed(message)) => self.problem(Some(&source.path), &message, false),
        }
        Ok(())
    }

    /// Apply playlists only after every track has been written. Existing
    /// members stay tagged; playlist members are ordered together after the first.
    async fn import_tags(
        &mut self,
        service: &Arc<ImportService>,
        tags: impl Iterator<Item = (String, Vec<PathBuf>, Option<String>, Option<PathBuf>)> + Send,
        cancelled: &AtomicBool,
    ) -> AppResult<()> {
        let mut tags = tags.peekable();
        if tags.peek().is_none() {
            return Ok(());
        }
        let state = self.state.clone();
        let catalog = &state.library.catalog;
        let existing = catalog.tags(TagQuery::new()).await?;
        let mut by_name = HashMap::new();
        for tag in &existing {
            by_name
                .entry(tag.name.clone())
                .or_insert_with(|| tag.id.clone());
        }
        for tag in existing {
            by_name.entry(tag.display_name).or_insert(tag.id);
        }
        let mut by_blob = HashMap::new();
        for (name, paths, description, image) in tags {
            if cancelled.load(Ordering::Acquire) {
                break;
            }
            let mut seen = HashSet::new();
            let mut tracks = Vec::new();
            for path in paths {
                if cancelled.load(Ordering::Acquire) {
                    break;
                }
                let Some(blob) = self.resolved.get(&path) else {
                    continue;
                };
                if !by_blob.contains_key(blob) {
                    by_blob.insert(*blob, catalog.tracks_with_blob(blob).await?);
                }
                for id in &by_blob[blob] {
                    if seen.insert(id.clone()) {
                        tracks.push(id.clone());
                    }
                }
            }
            if cancelled.load(Ordering::Acquire) {
                break;
            }
            // The user's picture, if the import has one for this tag.
            let mut picture = None;
            if let Some(path) = &image {
                match import_picture(&state, service, Some(path), cancelled).await {
                    Ok(Some(cover)) => picture = Some(cover),
                    Ok(None) => break,
                    Err(error) => {
                        self.problem(Some(path), &error.to_string(), false);
                        self.show(false);
                    }
                }
            }
            let tag = if let Some(id) = by_name.get(&name) {
                if let Some(cover) = picture {
                    let value = TagValue::Image(cover);
                    // Say, the tag was deleted meanwhile: the other tags still import.
                    if let Err(error) = catalog.edit_tag_field(id, value).await {
                        self.problem(image.as_deref(), &error.to_string(), false);
                        self.show(false);
                        continue;
                    }
                }
                id.clone()
            } else {
                // A new tag is created with the user's picture, else a generated one.
                let cover = match picture {
                    Some(cover) => cover,
                    None => match import_picture(&state, service, None, cancelled).await? {
                        Some(cover) => cover,
                        None => break,
                    },
                };
                let id = catalog.create_tag(name.clone(), cover).await?;
                by_name.insert(name, id.clone());
                id
            };
            // Counted once the catalog has it.
            if picture.is_some() {
                self.progress.done += 1;
                self.progress.tag_images_imported += 1;
                self.show(false);
            }
            if cancelled.load(Ordering::Acquire) {
                break;
            }
            if let Some(description) = description {
                match crate::catalog::tags::normalize_description(Some(description)) {
                    Ok(Some(description)) => {
                        catalog
                            .edit_tag_field(&tag, TagValue::Description(Some(description)))
                            .await?;
                    }
                    Ok(None) => {}
                    Err(error) => log::warn!("import: {error}"),
                }
            }
            if cancelled.load(Ordering::Acquire) {
                break;
            }
            if tracks.is_empty() {
                continue;
            }
            catalog.add_tag_to_tracks(&tag, &tracks).await?;
            let current = catalog
                .track_ids(
                    tape_core::TrackQuery::new()
                        .filter(tape_core::TrackFilter::has_tag(tag.clone()))
                        .sort([tape_core::TrackSort::TagOrder]),
                )
                .await?
                .into_iter()
                .filter(|id| seen.contains(id))
                .collect::<Vec<_>>();
            if current != tracks {
                // Batch moves preserve the tag's existing order, so move each
                // member after its predecessor to apply the playlist's order.
                for pair in tracks.windows(2) {
                    if cancelled.load(Ordering::Acquire) {
                        break;
                    }
                    catalog
                        .move_tracks_in_tag(&tag, &pair[1..], &Placement::After(pair[0].clone()))
                        .await?;
                }
            }
        }
        self.state.data_changed();
        Ok(())
    }

    /// Set the photos found in artist folders on the artist each folder is
    /// named after (the export's `file_name` of its name), replacing the ones
    /// it has. A folder matching no artist, or several, is a problem.
    async fn import_artist_images(
        &mut self,
        service: &Arc<ImportService>,
        images: Vec<ArtistImage>,
        cancelled: &AtomicBool,
    ) -> AppResult<()> {
        if images.is_empty() {
            return Ok(());
        }
        let state = self.state.clone();
        let catalog = &state.library.catalog;
        let mut by_folder: HashMap<String, Vec<ArtistId>> = HashMap::new();
        for artist in catalog.artists(ArtistQuery::new()).await? {
            by_folder
                .entry(file_name(&artist.name, "Unknown Artist"))
                .or_default()
                .push(artist.id);
        }
        for image in images {
            if cancelled.load(Ordering::Acquire) {
                break;
            }
            let artist = match by_folder.get(&image.folder).map(Vec::as_slice) {
                Some([artist]) => artist.clone(),
                found => {
                    let message = if found.is_some() {
                        "Several artists have this folder name"
                    } else {
                        "No artist has this folder name"
                    };
                    self.problem(Some(&image.path), message, false);
                    self.show(false);
                    continue;
                }
            };
            let cover = match import_picture(&state, service, Some(&image.path), cancelled).await {
                Ok(Some(cover)) => cover,
                Ok(None) => break,
                Err(error) => {
                    self.problem(Some(&image.path), &error.to_string(), false);
                    self.show(false);
                    continue;
                }
            };
            let value = match image.kind {
                ArtistImageKind::Image => ArtistValue::Image(Some(cover)),
                ArtistImageKind::Banner => ArtistValue::Banner(Some(cover)),
            };
            catalog
                .write(vec![OperationKind::SetArtistField { artist, value }])
                .await?;
            self.progress.done += 1;
            self.show(false);
        }
        self.state.data_changed();
        Ok(())
    }

    /// The sources imported before and unchanged since (same size, same
    /// modification time), whose file is here and whose track the library
    /// has, are counted as already there; the others are returned.
    async fn skip_unchanged(&mut self, sources: Vec<Source>) -> AppResult<Vec<Source>> {
        let paths: Vec<PathBuf> = sources.iter().map(|source| source.path.clone()).collect();
        let remembered = self.state.library.files.imported_sources(&paths).await?;
        let unchanged: HashMap<PathBuf, BlobId> = sources
            .iter()
            .filter_map(|source| {
                let known = remembered.get(&source.path)?;
                (known.size == source.size && known.modified == nanos(source.modified))
                    .then(|| (source.path.clone(), known.blob))
            })
            .collect();
        let blobs: Vec<BlobId> = unchanged.values().copied().collect();
        let used = self.state.library.catalog.used_among(&blobs).await?;
        let here = self.state.library.files.get_many(&blobs).await?;
        let skipped = |blob: &BlobId| {
            used.contains(blob)
                && here
                    .get(blob)
                    .is_some_and(|file| file.status == Status::Present && file.path.exists())
        };
        let (skip, keep): (Vec<Source>, Vec<Source>) = sources
            .into_iter()
            .partition(|source| unchanged.get(&source.path).is_some_and(skipped));
        for source in &skip {
            self.resolved
                .insert(source.path.clone(), unchanged[&source.path]);
        }
        self.progress.already_there += skip.len();
        self.progress.done += skip.len();
        Ok(keep)
    }

    /// A prepared source: its copy moved into place, its track joining the
    /// arrivals unless the library has it already.
    async fn take(&mut self, source: &Source, prepared: Prepared, remember: bool) -> AppResult<()> {
        let blob = prepared.audio.blob;
        if self.placing.is_none() {
            let unused_files = self.state.device.unused_files.clone();
            self.placing = Some(unused_files.lock_owned().await);
        }
        let library = &self.state.library;
        let known = self.pending.contains(&blob)
            || !library.catalog.tracks_with_blob(&blob).await?.is_empty();
        // Even for a known track: the file may not be here (imported by
        // another device, or missing), and the import then serves as a
        // download.
        if let Err(error) = place(library, &prepared.audio, Kind::Audio).await {
            if let Some(cover) = &prepared.cover {
                discard(cover).await;
            }
            self.problem(Some(&source.path), &error.to_string(), false);
            return Ok(());
        }
        self.resolved.insert(source.path.clone(), blob);
        let arrivals = &self.state.arrivals;
        if remember {
            arrivals.add_source(ImportedSource {
                path: source.path.clone(),
                size: source.size,
                modified: nanos(source.modified),
                blob,
            });
        }
        self.progress.done += 1;
        if known {
            if let Some(cover) = &prepared.cover {
                discard(cover).await;
            }
            // Its file may have been missing here.
            arrivals.add_files([blob]);
            self.progress.already_there += 1;
            return Ok(());
        }
        let cover = match &prepared.cover {
            Some(cover) => match place(library, cover, Kind::Cover).await {
                Ok(()) => Some(Cover {
                    blob: cover.blob,
                    size: cover.size,
                }),
                Err(error) => {
                    log::warn!("import: cover not kept: {error}");
                    None
                }
            },
            None => None,
        };
        let mut track = prepared.track;
        track.cover = cover;
        self.pending.insert(blob);
        arrivals.add_track(track);
        self.progress.imported += 1;
        Ok(())
    }

    /// Writes the arrivals: the tracks of the files placed, with them.
    async fn write(&mut self) -> AppResult<()> {
        // Released when the tracks are written, or failed to be.
        let _placing = self.placing.take();
        self.pending.clear();
        self.state.arrivals.write(&self.state).await?;
        Ok(())
    }

    fn problem(&mut self, path: Option<&Path>, message: &str, unsupported: bool) {
        if unsupported {
            self.progress.unsupported += 1;
        } else {
            self.progress.failed += 1;
        }
        self.progress.done += 1;
        if self.progress.problems.len() < MAX_PROBLEMS {
            self.progress.problems.push((
                path.map(Path::to_owned).unwrap_or_default(),
                message.to_owned(),
            ));
        }
    }

    fn show(&mut self, now: bool) {
        if now || self.shown.elapsed() >= SHOW_EVERY {
            self.shown = Instant::now();
            let progress = self.progress.clone();
            self.state
                .update_status(|status| status.import = Some(progress));
        }
    }
}

/// A tag's or an artist's picture placed in the library: the file at `path`,
/// or a generated one. `None` when the import was cancelled.
async fn import_picture(
    state: &AppState,
    service: &Arc<ImportService>,
    path: Option<&Path>,
    cancelled: &AtomicBool,
) -> AppResult<Option<Cover>> {
    let service = Arc::clone(service);
    let path = path.map(Path::to_owned);
    let file = tokio::task::spawn_blocking(move || match path {
        Some(path) => crate::files::images::prepare(&path, &service.scratch),
        None => crate::files::images::generate(&service.scratch),
    })
    .await
    .map_err(|error| AppError::Failed(error.to_string()))??;
    let _placing = state.device.unused_files.lock().await;
    if cancelled.load(Ordering::Acquire) {
        discard(&file).await;
        return Ok(None);
    }
    place(&state.library, &file, Kind::Cover).await?;
    Ok(Some(Cover {
        blob: file.blob,
        size: file.size,
    }))
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Audio,
    Cover,
}

/// Moves `file` into place, or deletes it if the device has the file
/// already or is downloading it. A `missing` file is replaced.
///
/// On a task of its own: the session ending (another library opened)
/// does not cut it between reserving the row and settling it.
pub(crate) async fn place(library: &Library, file: &PreparedFile, kind: Kind) -> AppResult<()> {
    let (library, file) = (library.clone(), file.clone());
    tokio::spawn(async move { place_now(&library, &file, kind).await })
        .await
        .map_err(|error| AppError::Failed(format!("import: {error}")))?
}

async fn place_now(library: &Library, file: &PreparedFile, kind: Kind) -> AppResult<()> {
    let blob = file.blob;
    let destination = match kind {
        Kind::Audio => library.storage.audio_path(&blob, Some(file.extension)),
        Kind::Cover => library
            .storage
            .artwork_original_path(&blob, Some(file.extension)),
    };
    if library.files.locate(file.blob).await?.is_some() {
        discard(file).await;
        return Ok(());
    }
    // A cover whose header cannot be read is not an image.
    let image = match kind {
        Kind::Audio => None,
        Kind::Cover => {
            let path = file.path.clone();
            let size = tokio::task::spawn_blocking(move || image_size_of(&path))
                .await
                .ok()
                .flatten();
            if size.is_none() {
                discard(file).await;
                return Err(AppError::Failed("the cover is not an image".into()));
            }
            size
        }
    };
    let row = StoredFile {
        blob: file.blob,
        path: destination.clone(),
        status: Status::Downloading,
        size: file.size,
        image: None,
    };
    if !library.files.claim_for_import(&row).await? {
        // Being downloaded: the download goes on.
        discard(file).await;
        return Ok(());
    }
    let moved = async {
        if let Some(parent) = destination.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }
        tokio::fs::rename(&file.path, &destination).await
    };
    if let Err(error) = moved.await {
        let _ = library.files.abandon_download(file.blob).await;
        discard(file).await;
        return Err(AppError::Failed(format!(
            "cannot write {}: {error}",
            destination.display()
        )));
    }
    library
        .files
        .finish_download(file.blob, &destination, image)
        .await?;
    if kind == Kind::Cover {
        thumbnails(&*library.storage, &blob, &destination).await;
    }
    Ok(())
}

/// Thumbnails make covers quick to show; the original is enough without
/// them.
async fn thumbnails(storage: &dyn LibraryStorageService, blob: &BlobId, path: &Path) {
    let Ok(bytes) = tokio::fs::read(path).await else {
        return;
    };
    if let Err(error) = write_artwork_thumbnails(storage, blob, &bytes).await {
        log::warn!("no thumbnails for an imported cover: {error}");
    }
}

async fn discard(file: &PreparedFile) {
    let _ = tokio::fs::remove_file(&file.path).await;
}

async fn discard_all(prepared: &Prepared) {
    discard(&prepared.audio).await;
    if let Some(cover) = &prepared.cover {
        discard(cover).await;
    }
}

/// Files prepared at a time: one core is left to playback and the UI.
fn workers() -> usize {
    std::thread::available_parallelism()
        .map_or(1, |cores| cores.get().saturating_sub(1))
        .clamp(1, 16)
}

fn nanos(time: SystemTime) -> i64 {
    time.duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |since| {
            i64::try_from(since.as_nanos()).unwrap_or(i64::MAX)
        })
}

/// Rows left `downloading` by a run of the app that stopped while writing
/// files (a crash during an import or a download), when no download
/// service settles them (the network is off): a whole file is kept, the
/// others are forgotten and deleted. Without this, an import of the same
/// file would take the row for a running download and drop its copy.
pub(crate) async fn settle_leftovers(files: &tape_storage::Storage) {
    for row in files
        .with_status(Status::Downloading)
        .await
        .unwrap_or_default()
    {
        if tape_storage::is_file_of(&row.path, row.blob, row.size).await
            && files
                .finish_download(row.blob, &row.path, image_size_of(&row.path))
                .await
                .unwrap_or(false)
        {
            continue;
        }
        if let Ok(Some(path)) = files.abandon_download(row.blob).await {
            let _ = tokio::fs::remove_file(path).await;
        }
    }
}

/// The scratch folder, emptied: copies left by an import the app did not
/// finish are of no use.
pub(crate) fn empty_scratch(scratch: &Path) {
    let _ = std::fs::remove_dir_all(scratch);
    let _ = std::fs::create_dir_all(scratch);
}
