//! Files gone from the disk behind the app's back, on the desktop: the
//! system tells the app (inotify, FSEvents, ReadDirectoryChangesW) instead of
//! the app looking at each file. Views show a file as here when its storage
//! row says so; this task keeps the rows true:
//!
//! - when the session starts, the files the storage has are compared with
//!   the folders that hold them (one listing per folder): files deleted while
//!   the app was closed;
//! - then each file deleted or moved away in the watched folders
//!   (`LibraryStorageService::watched_folders`) is looked up: one the
//!   storage has as here goes through `Storage::locate`, which records it
//!   missing, and the views are published again.
//!
//! Where nothing is watched (mobile), a file gone is found when it is opened
//! (playback, export), which goes through `Storage::locate` too.

use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::path::PathBuf;
use std::time::Duration;

use notify::event::{ModifyKind, RemoveKind};
use notify::{Event, EventKind, RecursiveMode, Watcher};
use tape_core::BlobId;
use tape_storage::{Status, StoredFile};
use tokio::sync::mpsc;

use crate::state::app::AppState;

/// Events within this time of the first are handled together: a folder
/// emptied is one look-up. A fixed window, so a steady stream of events (a
/// download writing files) does not hold back a deletion.
const BURST: Duration = Duration::from_millis(200);

/// Watches the app's folders for the session; returns when the watcher
/// stops (the session ends).
pub(crate) async fn watch_files(state: AppState) {
    let folders = state.library.storage.watched_folders();
    if folders.is_empty() {
        return;
    }
    let (sender, mut events) = mpsc::unbounded_channel();
    let watcher = notify::recommended_watcher(move |event| {
        let _ = sender.send(event);
    });
    let mut watcher = match watcher {
        Ok(watcher) => watcher,
        Err(error) => {
            log::warn!("cannot watch the app's files: {error}");
            return;
        }
    };
    for folder in &folders {
        if let Err(error) = std::fs::create_dir_all(folder) {
            log::warn!("cannot make {}: {error}", folder.display());
        }
        if let Err(error) = watcher.watch(folder, RecursiveMode::Recursive) {
            log::warn!("cannot watch {}: {error}", folder.display());
        }
    }
    // Watched first: a file deleted during the sweep is not missed.
    sweep(&state).await;
    while let Some(event) = events.recv().await {
        let mut gone = Gone::default();
        gone.add(event);
        let end = tokio::time::Instant::now() + BURST;
        while let Ok(Some(event)) = tokio::time::timeout_at(end, events.recv()).await {
            gone.add(event);
        }
        if gone.everything {
            sweep(&state).await;
        } else if !gone.paths.is_empty() {
            let paths: Vec<PathBuf> = gone.paths.into_iter().collect();
            match state.library.files.present_at(&paths).await {
                Ok(files) => record_gone(&state, files).await,
                Err(error) => log::warn!("cannot look up deleted files: {error}"),
            }
        }
    }
}

/// What a burst of events may have taken away.
#[derive(Default)]
struct Gone {
    /// Files deleted or moved away.
    paths: HashSet<PathBuf>,
    /// A folder went (or the system lost track): every file is looked at.
    everything: bool,
}

impl Gone {
    fn add(&mut self, event: notify::Result<Event>) {
        let event = match event {
            Ok(event) => event,
            Err(error) => {
                log::warn!("watching the app's files: {error}");
                self.everything = true;
                return;
            }
        };
        if event.need_rescan() {
            self.everything = true;
            return;
        }
        match event.kind {
            EventKind::Remove(RemoveKind::Folder | RemoveKind::Other) | EventKind::Other => {
                self.everything = true;
            }
            // A move away is a rename: its first path is the one gone.
            EventKind::Remove(_) | EventKind::Modify(ModifyKind::Name(_)) => {
                self.paths.extend(event.paths);
            }
            _ => {}
        }
    }
}

/// Every file the storage has as here, compared with its folder's listing.
async fn sweep(state: &AppState) {
    let files = match state.library.files.with_status(Status::Present).await {
        Ok(files) => files,
        Err(error) => {
            log::warn!("cannot read the files to check: {error}");
            return;
        }
    };
    let started = std::time::Instant::now();
    let count = files.len();
    let gone = tokio::task::spawn_blocking(move || not_listed(files))
        .await
        .unwrap_or_default();
    log::info!(
        "checked {count} files on the disk in {} ms, {} gone",
        started.elapsed().as_millis(),
        gone.len()
    );
    record_gone(state, gone).await;
}

/// The files not in their folder's listing: one listing per folder, not one
/// look-up per file. A folder that cannot be read has none.
fn not_listed(files: Vec<StoredFile>) -> Vec<StoredFile> {
    let mut by_folder: HashMap<PathBuf, Vec<StoredFile>> = HashMap::new();
    for file in files {
        let folder = file.path.parent().map(PathBuf::from).unwrap_or_default();
        by_folder.entry(folder).or_default().push(file);
    }
    let mut gone = Vec::new();
    for (folder, files) in by_folder {
        let listed: HashSet<OsString> = std::fs::read_dir(&folder)
            .map(|entries| entries.flatten().map(|entry| entry.file_name()).collect())
            .unwrap_or_default();
        gone.extend(files.into_iter().filter(|file| {
            file.path
                .file_name()
                .is_none_or(|name| !listed.contains(name))
        }));
    }
    gone
}

/// `Storage::locate` records missing those really gone (it looks again,
/// and changes a row only if it still says here); the views follow.
async fn record_gone(state: &AppState, files: Vec<StoredFile>) {
    // No file marked on this device between the look and the write.
    let _held = state.arrivals.hold().await;
    let mut gone = Vec::new();
    for blob in files
        .into_iter()
        .map(|file| file.blob)
        .collect::<Vec<BlobId>>()
    {
        match state.library.files.locate(blob).await {
            Ok(None) => gone.push(blob),
            Ok(Some(_)) => {}
            Err(error) => log::warn!("cannot check a file: {error}"),
        }
    }
    // No longer on this device; still reported (ADR 0001, `AcquiredFiles`).
    if let Err(error) = state.library.catalog.set_on_device(&gone, false).await {
        log::warn!("cannot record files gone: {error:?}");
    }
    if !gone.is_empty() {
        log::info!("files gone from the disk: views published again");
        state.files_changed();
    }
}
