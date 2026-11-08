//! Importing (ADR 0006, sections 4 to 6): a background task of the
//! library session that nothing waits for.
//!
//! One import at a time; another one asked for waits its turn. Each file
//! is prepared by the device's [`Importer`] in a `spawn_blocking` of its
//! own, a few at a time. The copies are moved into place as they come, and
//! their tracks written by batches: they appear in the library while the
//! import runs.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use tape_core::BlobId as BlobText;
use tape_core::ops::{BlobId, NewTrack};
use tape_storage::{ImportedSource, Status, StoredFile};
use tokio::runtime::Handle;
use tokio::sync::Notify;
use tokio::task::JoinSet;

use crate::importer::{ImportError, Importer, Prepared, PreparedFile, Source};
use crate::library_storage::LibraryStorageService;
use crate::managers::library::{storage_error, write_artwork_thumbnails};
use crate::modes::app::AppState;
use crate::{
    AppCommand, AppError, AppResult, CommandSender, ImportProgressPhase, ImportProgressViewModel,
    Library,
};

/// Tracks written at a time.
const BATCH: usize = 100;
/// The progress is shown at most this often.
const SHOW_EVERY: Duration = Duration::from_millis(100);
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
    paths: VecDeque<PathBuf>,
    /// The flag of the import running, if any.
    running: Option<Arc<AtomicBool>>,
}

impl ImportQueue {
    fn lock(&self) -> std::sync::MutexGuard<'_, Waiting> {
        self.waiting
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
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
    commands: CommandSender<AppCommand>,
) {
    state.update_status(|status| status.can_import = service.is_some());
    let Some(service) = service else {
        return;
    };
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
                    run(&state, &service, &commands, root, &cancelled).await;
                    state.imports.lock().running = None;
                }
                None => state.imports.wake.notified().await,
            }
        }
    });
}

/// The `ImportPath` command: import `root` after the imports already asked
/// for.
pub(crate) fn import(state: &AppState, root: PathBuf) -> AppResult<()> {
    if !state.status().can_import {
        return Err(AppError::new("importing is not available on this device"));
    }
    let waiting = {
        let mut waiting = state.imports.lock();
        waiting.paths.push_back(root);
        waiting.paths.len()
    };
    state.imports.wake.notify_one();
    state.update_status(|status| {
        if let Some(import) = status.import.as_mut()
            && matches!(
                import.phase,
                ImportProgressPhase::Listing | ImportProgressPhase::Importing
            )
        {
            import.waiting = waiting;
        }
    });
    Ok(())
}

/// The `CancelImports` command: stop the import running and drop those
/// waiting. The files already imported stay.
pub(crate) fn cancel(state: &AppState) -> AppResult<()> {
    let mut waiting = state.imports.lock();
    waiting.paths.clear();
    if let Some(running) = &waiting.running {
        running.store(true, Ordering::Release);
    }
    Ok(())
}

/// One import, to its end. Its outcome is in the status view.
async fn run(
    state: &AppState,
    service: &Arc<ImportService>,
    commands: &CommandSender<AppCommand>,
    root: PathBuf,
    cancelled: &Arc<AtomicBool>,
) {
    eprintln!("[tape-app] importing {}", root.display());
    let mut import = Import {
        state: state.clone(),
        library: state.library.clone(),
        commands: commands.clone(),
        progress: ImportProgressViewModel {
            path: root.clone(),
            phase: ImportProgressPhase::Listing,
            total: None,
            done: 0,
            imported: 0,
            already_there: 0,
            unsupported: 0,
            failed: 0,
            problems: Vec::new(),
            waiting: state.imports.lock().paths.len(),
        },
        shown: Instant::now(),
        batch: Vec::new(),
        sources: Vec::new(),
        in_batch: HashSet::new(),
    };
    import.show(true);
    let outcome = import.run(service, root, cancelled).await;
    import.progress.phase = if cancelled.load(Ordering::Acquire) {
        ImportProgressPhase::Cancelled
    } else {
        ImportProgressPhase::Finished
    };
    import.progress.waiting = state.imports.lock().paths.len();
    if let Err(error) = outcome {
        eprintln!("[tape-app] import failed: {}", error.message);
        state.update_status(|status| status.last_error = Some(error.message));
    }
    import.show(true);
    eprintln!(
        "[tape-app] import ended: {} imported, {} already there, {} unsupported, {} failed",
        import.progress.imported,
        import.progress.already_there,
        import.progress.unsupported,
        import.progress.failed
    );
}

/// A new track waiting for its batch.
struct Pending {
    track: NewTrack,
    /// Its cover, placed.
    cover: Option<(BlobText, u64)>,
}

struct Import {
    state: AppState,
    library: Library,
    commands: CommandSender<AppCommand>,
    progress: ImportProgressViewModel,
    shown: Instant,
    batch: Vec<Pending>,
    /// The sources dealt with since the last batch, remembered with it.
    sources: Vec<ImportedSource>,
    /// The blobs of the batch: a second source with the same audio is the
    /// same track.
    in_batch: HashSet<BlobId>,
}

impl Import {
    async fn run(
        &mut self,
        service: &Arc<ImportService>,
        root: PathBuf,
        cancelled: &AtomicBool,
    ) -> AppResult<()> {
        let importer = Arc::clone(&service.importer);
        let sources = tokio::task::spawn_blocking(move || importer.list(&root))
            .await
            .map_err(|error| AppError::new(format!("import: {error}")))?
            .map_err(|error| AppError::new(format!("import: {error}")))?;
        self.progress.total = Some(sources.len());
        self.progress.phase = ImportProgressPhase::Importing;
        self.show(true);

        let sources = self.skip_unchanged(sources).await?;
        tokio::fs::create_dir_all(&service.scratch)
            .await
            .map_err(|error| AppError::new(format!("import: {error}")))?;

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
            let (source, prepared) = match joined {
                Ok(joined) => joined,
                Err(error) => {
                    self.problem(None, &format!("import: {error}"), false);
                    continue;
                }
            };
            match prepared {
                // Stopped: what was being prepared is dropped.
                Ok(prepared) if cancelled.load(Ordering::Acquire) => discard_all(&prepared).await,
                Ok(prepared) => self.take(&source, prepared).await?,
                Err(ImportError::Unsupported(message)) => {
                    self.problem(Some(&source.path), &message, true)
                }
                Err(ImportError::Failed(message)) => {
                    self.problem(Some(&source.path), &message, false)
                }
            }
            if self.batch.len() >= BATCH {
                self.write_batch().await?;
            }
            self.show(false);
        }
        self.write_batch().await
    }

    /// The sources imported before and unchanged since (same size, same
    /// modification time), whose file is here and whose track the library
    /// has, are counted as already there; the others are returned.
    async fn skip_unchanged(&mut self, sources: Vec<Source>) -> AppResult<Vec<Source>> {
        let paths: Vec<PathBuf> = sources.iter().map(|source| source.path.clone()).collect();
        let remembered = self
            .library
            .files
            .imported_sources(&paths)
            .await
            .map_err(storage_error)?;
        let unchanged: HashMap<PathBuf, BlobId> = sources
            .iter()
            .filter_map(|source| {
                let known = remembered.get(&source.path)?;
                (known.size == source.size && known.modified == nanos(source.modified))
                    .then(|| (source.path.clone(), known.blob))
            })
            .collect();
        let blobs: Vec<BlobId> = unchanged.values().copied().collect();
        let texts: Vec<BlobText> = blobs.iter().map(|blob| BlobText::from(*blob)).collect();
        let used = self
            .library
            .catalog
            .used_among(&texts)
            .await
            .map_err(|error| AppError::new(format!("catalog error: {error:?}")))?;
        let here = self
            .library
            .files
            .get_many(&blobs)
            .await
            .map_err(storage_error)?;
        let skipped = |blob: &BlobId| {
            used.contains(&BlobText::from(*blob))
                && here
                    .get(blob)
                    .is_some_and(|file| file.status == Status::Present && file.path.exists())
        };
        let (skip, keep): (Vec<Source>, Vec<Source>) = sources
            .into_iter()
            .partition(|source| unchanged.get(&source.path).is_some_and(skipped));
        self.progress.already_there += skip.len();
        self.progress.done += skip.len();
        Ok(keep)
    }

    /// A prepared source: its copy moved into place, its track joining the
    /// batch unless the library has it already.
    async fn take(&mut self, source: &Source, prepared: Prepared) -> AppResult<()> {
        let blob = prepared.audio.blob;
        let known = self.in_batch.contains(&blob)
            || !self
                .library
                .catalog
                .tracks_with_blob(&BlobText::from(blob))
                .await
                .map_err(|error| AppError::new(format!("catalog error: {error:?}")))?
                .is_empty();
        // Even for a known track: the file may not be here (imported by
        // another device, or missing), and the import then serves as a
        // download.
        if let Err(error) = place(&self.library, &prepared.audio, Kind::Audio).await {
            if let Some(cover) = &prepared.cover {
                discard(cover).await;
            }
            self.problem(Some(&source.path), &error.message, false);
            return Ok(());
        }
        self.sources.push(ImportedSource {
            path: source.path.clone(),
            size: source.size,
            modified: nanos(source.modified),
            blob,
        });
        self.progress.done += 1;
        if known {
            if let Some(cover) = &prepared.cover {
                discard(cover).await;
            }
            self.progress.already_there += 1;
            return Ok(());
        }
        let cover = match &prepared.cover {
            Some(cover) => match place(&self.library, cover, Kind::Cover).await {
                Ok(()) => Some((BlobText::from(cover.blob), cover.size)),
                Err(error) => {
                    eprintln!("[tape-app] import: cover not kept: {}", error.message);
                    None
                }
            },
            None => None,
        };
        self.in_batch.insert(blob);
        self.batch.push(Pending {
            track: prepared.track,
            cover,
        });
        Ok(())
    }

    /// Writes the tracks of the batch, their covers, and the sources dealt
    /// with, then asks for the views to be refreshed.
    async fn write_batch(&mut self) -> AppResult<()> {
        let batch = std::mem::take(&mut self.batch);
        let sources = std::mem::take(&mut self.sources);
        self.in_batch.clear();
        if !batch.is_empty() {
            let audio: Vec<BlobText> = batch
                .iter()
                .map(|pending| BlobText::from(pending.track.blob))
                .collect();
            // A track and its cover in one transaction: a crash between the
            // two would lose the cover for good, since the track would be
            // known at the next import.
            let ids = self
                .library
                .catalog
                .register_tracks_with_covers(
                    batch
                        .into_iter()
                        .map(|pending| (pending.track, pending.cover))
                        .collect(),
                )
                .await
                .map_err(|error| AppError::new(format!("catalog error: {error:?}")))?;
            self.progress.imported += ids.len();
            // A file another job is still downloading is reported when that
            // download ends.
            crate::file_reports::report_present(&self.library, audio).await;
            let _ = self.commands.dispatch(AppCommand::RefreshLibrary);
        }
        self.library
            .files
            .record_imported_sources(&sources)
            .await
            .map_err(storage_error)?;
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Audio,
    Cover,
}

/// Moves `file` into place, or deletes it if the device has the file
/// already or is downloading it. A `missing` file is replaced.
///
/// On a task of its own: the session ending (another library opened)
/// does not cut it between reserving the row and settling it.
async fn place(library: &Library, file: &PreparedFile, kind: Kind) -> AppResult<()> {
    let (library, file) = (library.clone(), file.clone());
    tokio::spawn(async move { place_now(&library, &file, kind).await })
        .await
        .map_err(|error| AppError::new(format!("import: {error}")))?
}

async fn place_now(library: &Library, file: &PreparedFile, kind: Kind) -> AppResult<()> {
    let text = BlobText::from(file.blob);
    let destination = match kind {
        Kind::Audio => library.storage.audio_path(&text, Some(file.extension)),
        Kind::Cover => library
            .storage
            .artwork_original_path(&text, Some(file.extension)),
    };
    if library
        .files
        .locate(file.blob)
        .await
        .map_err(storage_error)?
        .is_some()
    {
        discard(file).await;
        return Ok(());
    }
    let row = StoredFile {
        blob: file.blob,
        path: destination.clone(),
        status: Status::Downloading,
        size: file.size,
    };
    if !library
        .files
        .claim_for_import(&row)
        .await
        .map_err(storage_error)?
    {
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
        return Err(AppError::new(format!(
            "cannot write {}: {error}",
            destination.display()
        )));
    }
    library
        .files
        .finish_download(file.blob, &destination)
        .await
        .map_err(storage_error)?;
    if kind == Kind::Cover {
        thumbnails(&*library.storage, &text, &destination).await;
    }
    Ok(())
}

/// Thumbnails make covers quick to show; the original is enough without
/// them.
async fn thumbnails(storage: &dyn LibraryStorageService, blob: &BlobText, path: &Path) {
    let Ok(bytes) = tokio::fs::read(path).await else {
        return;
    };
    if let Err(error) = write_artwork_thumbnails(storage, blob, &bytes).await {
        eprintln!(
            "[tape-app] no thumbnails for an imported cover: {}",
            error.message
        );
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
                .finish_download(row.blob, &row.path)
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
