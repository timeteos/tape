//! Audio files arriving on this device, imported or downloaded, and telling
//! the other devices (ADR 0005, "Arrivals").
//!
//! - The screen follows a file as soon as it is here: a download's track is
//!   marked on this device with its download marks (`downloads::start_marks`),
//!   an import's with its registration.
//! - The other devices are told in batches. [`Arrivals`] holds what arrived,
//!   and is written in one transaction ([`tape_catalog::Catalog::record_arrivals`])
//!   when it holds [`MAX_FILES_PER_OPERATION`] files, [`WRITE_AFTER`] after
//!   the first of them, or when nothing is left to import or download. An
//!   import's tracks are registered in that write, with their files: a track
//!   is never there without its file. The import writes them itself (it
//!   holds the files it placed until then); the session's task
//!   ([`start_arrivals`]) writes the rest.
//! - When nothing is left to import or download, what arrived is measured
//!   (ADR 0007).
//!
//! Writing never fails what triggered it, except an import: errors are
//! logged, and what was not written is written with the next batch.

use std::collections::BTreeSet;
use std::sync::Mutex;
use std::time::Duration;

use tape_catalog::CatalogCommit;
use tape_core::BlobId;
use tape_core::ops::{DeviceId, MAX_FILES_PER_OPERATION, NewTrack, OperationKind};
use tape_storage::{ImportedSource, Status};
use tokio::runtime::Handle;
use tokio::sync::Notify;
use tokio::sync::broadcast::error::RecvError;
use tokio::time::Instant;

use crate::state::app::AppState;
use crate::{AppResult, Library};

/// The longest a file waits before the other devices are told of it: long,
/// so that a download or an import packs many files in each operation.
pub(crate) const WRITE_AFTER: Duration = Duration::from_secs(128);

/// What arrived and is not written yet, for the open library.
#[derive(Default)]
pub(crate) struct Arrivals {
    pending: Mutex<Pending>,
    /// Wakes the session's task: files arrived, or an import ended.
    wake: Notify,
    /// Held by a write, and while files are marked on this device or
    /// released: no deletion comes between reading the storage and writing.
    writing: tokio::sync::Mutex<()>,
    /// Asks the measuring task for a pass (ADR 0007).
    pub(crate) measure: Notify,
}

#[derive(Default)]
struct Pending {
    batch: Batch,
    /// When the first item of the batch arrived.
    since: Option<Instant>,
    /// Files arrived since the last measuring pass.
    unmeasured: bool,
}

/// What one write records.
#[derive(Default)]
struct Batch {
    /// Imported tracks, to register.
    tracks: Vec<NewTrack>,
    /// The import's sources dealt with, remembered once their tracks are.
    sources: Vec<ImportedSource>,
    files: BTreeSet<BlobId>,
}

impl Batch {
    fn is_empty(&self) -> bool {
        self.tracks.is_empty() && self.sources.is_empty() && self.files.is_empty()
    }
}

impl Pending {
    /// Files arrived (a track's included); returns whether one is new.
    fn arrived(&mut self, files: impl IntoIterator<Item = BlobId>) -> bool {
        let before = self.batch.files.len();
        self.batch.files.extend(files);
        let new = self.batch.files.len() > before;
        if new {
            self.since.get_or_insert_with(Instant::now);
            self.unmeasured = true;
        }
        new
    }

    fn is_due(&self) -> bool {
        self.batch.files.len() >= MAX_FILES_PER_OPERATION
            || self
                .since
                .is_some_and(|since| since.elapsed() >= WRITE_AFTER)
    }

    fn take(&mut self) -> Batch {
        self.since = None;
        std::mem::take(&mut self.batch)
    }

    /// A batch that could not be written, before what came since; tried
    /// again in [`WRITE_AFTER`].
    fn put_back(&mut self, mut batch: Batch) {
        batch.tracks.append(&mut self.batch.tracks);
        batch.sources.append(&mut self.batch.sources);
        batch.files.append(&mut self.batch.files);
        self.batch = batch;
        self.since = Some(Instant::now());
    }

    fn forget(&mut self, blobs: &[BlobId]) {
        for blob in blobs {
            self.batch.files.remove(blob);
        }
        if self.batch.is_empty() {
            self.since = None;
        }
    }

    /// Whether nothing is pending and files arrived since the last measuring
    /// pass, which is then asked for.
    fn take_unmeasured(&mut self) -> bool {
        self.batch.is_empty() && std::mem::take(&mut self.unmeasured)
    }
}

impl Arrivals {
    fn lock(&self) -> std::sync::MutexGuard<'_, Pending> {
        self.pending
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Files the device storage has now.
    pub(crate) fn add_files(&self, files: impl IntoIterator<Item = BlobId>) {
        if self.lock().arrived(files) {
            self.wake.notify_one();
        }
    }

    /// An imported track, its file placed. The import writes it.
    pub(crate) fn add_track(&self, track: NewTrack) {
        let mut pending = self.lock();
        pending.arrived([track.blob]);
        pending.batch.tracks.push(track);
    }

    /// An import's source dealt with.
    pub(crate) fn add_source(&self, source: ImportedSource) {
        self.lock().batch.sources.push(source);
    }

    /// Whether what is pending is to be written now: as many files as one
    /// operation holds, or the first of them waited long enough.
    pub(crate) fn is_due(&self) -> bool {
        self.lock().is_due()
    }

    /// The import ended: the session's task writes what is left.
    pub(crate) fn import_ended(&self) {
        self.wake.notify_one();
    }

    /// Write everything pending, in one transaction: the imported tracks
    /// registered, the files the device storage has marked as on this device
    /// and reported. A write that fails leaves it pending.
    pub(crate) async fn write(&self, state: &AppState) -> AppResult<()> {
        let _writing = self.writing.lock().await;
        let batch = self.lock().take();
        if batch.is_empty() {
            return Ok(());
        }
        let library = &state.library;
        let written = async {
            let blobs: Vec<BlobId> = batch.files.iter().copied().collect();
            // A file deleted meanwhile is not reported.
            let present = present(library, &blobs).await?;
            let ids = (library.catalog)
                .record_arrivals(batch.tracks.clone(), present)
                .await?;
            AppResult::Ok(ids.len())
        };
        let registered = match written.await {
            Ok(registered) => registered,
            Err(error) => {
                self.lock().put_back(batch);
                return Err(error);
            }
        };
        if registered > 0 {
            state.data_changed();
        } else {
            state.files_changed();
        }
        // Not remembered: a next import of these sources finds them known.
        if let Err(error) = library.files.record_imported_sources(&batch.sources).await {
            log::warn!("cannot remember the imported sources: {error}");
        }
        Ok(())
    }

    /// Held while files are marked on this device from the storage: no
    /// deletion runs meanwhile.
    pub(crate) async fn hold(&self) -> tokio::sync::MutexGuard<'_, ()> {
        self.writing.lock().await
    }

    /// Files released (under [`Self::hold`]): they leave the arrivals.
    pub(crate) fn forget(&self, blobs: &[BlobId]) {
        self.lock().forget(blobs);
    }
}

/// Of `blobs`, those the device storage has.
pub(crate) async fn present(library: &Library, blobs: &[BlobId]) -> AppResult<Vec<BlobId>> {
    let stored = library.files.get_many(blobs).await?;
    Ok(stored
        .into_values()
        .filter(|file| file.status == Status::Present)
        .map(|file| file.blob)
        .collect())
}

/// Of `blobs`, those the device storage has are marked as on this device
/// and will be reported: files found where the library did not expect them
/// (a download asked for files already here, a deletion that failed, a
/// track another device registered for a file this one has).
pub(crate) async fn found_present(state: &AppState, blobs: &[BlobId]) {
    if blobs.is_empty() {
        return;
    }
    let held = state.arrivals.hold().await;
    let present = match present(&state.library, blobs).await {
        Ok(present) => present,
        Err(error) => {
            log::warn!("cannot read the device storage: {error}");
            return;
        }
    };
    match state.library.catalog.set_on_device(&present, true).await {
        Ok(true) => state.files_changed(),
        Ok(false) => {}
        Err(error) => log::warn!("cannot mark files on this device: {error:?}"),
    }
    drop(held);
    state.arrivals.add_files(present);
}

/// What the device has and the library has not told the others yet, e.g.
/// after a crash: pending again.
pub(crate) async fn catch_up(state: &AppState) {
    match state.library.catalog.unreported_blobs().await {
        Ok(blobs) => state.arrivals.add_files(blobs),
        Err(error) => log::warn!("cannot list unreported files: {error:?}"),
    }
}

/// For the open library: catch up, then gather each track other devices
/// registered for a file this one has, and write what is pending when it is
/// due (an import writes its own while it runs; the download marks add the
/// files downloaded).
pub(crate) fn start_arrivals(state: &AppState, runtime: &Handle) {
    let state = state.clone();
    let mut commits = state.library.catalog.subscribe_commits();
    let downloads = (state.device.network.as_ref()).map(|network| network.downloads.state());
    let local = state.library.catalog.device_id();
    state.clone().spawn_session_task(runtime, async move {
        catch_up(&state).await;
        loop {
            // While an import runs, it writes; its end wakes this task.
            let deadline = if state.imports.is_running() {
                None
            } else {
                state.arrivals.lock().since.map(|since| since + WRITE_AFTER)
            };
            tokio::select! {
                commit = commits.recv() => match commit {
                    Ok(commit) => found_present(&state, &registered_by_others(&commit, local)).await,
                    // Some tracks registered may have a file here.
                    Err(RecvError::Lagged(_)) => {
                        let held = state.arrivals.hold().await;
                        crate::files::downloads::mark_stored(&state.library).await;
                        drop(held);
                        catch_up(&state).await;
                    }
                    Err(RecvError::Closed) => return,
                },
                () = sleep_until(deadline) => {}
                () = state.arrivals.wake.notified() => {}
            }
            // While an import runs, it writes.
            if state.imports.is_running() {
                continue;
            }
            let idle = state.imports.is_idle()
                && (downloads.as_ref()).is_none_or(|downloads| downloads.borrow().is_idle());
            if !idle && !state.arrivals.is_due() {
                continue;
            }
            if let Err(error) = state.arrivals.write(&state).await {
                log::warn!("cannot record the files arrived: {error}");
            }
            if idle && state.arrivals.lock().take_unmeasured() {
                state.arrivals.measure.notify_one();
            }
        }
    });
}

/// The files of the tracks other devices registered.
fn registered_by_others(commit: &CatalogCommit, local: DeviceId) -> Vec<BlobId> {
    (commit.operations.iter())
        .filter(|operation| operation.author() != local)
        .filter_map(|operation| match &operation.kind {
            OperationKind::RegisterTrack(track) => Some(track.blob),
            _ => None,
        })
        .collect()
}

async fn sleep_until(deadline: Option<Instant>) {
    match deadline {
        Some(deadline) => tokio::time::sleep_until(deadline).await,
        None => std::future::pending().await,
    }
}
