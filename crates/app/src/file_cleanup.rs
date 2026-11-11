//! Deleting the files no library on the device uses, when the device has
//! left a library (ADR 0003, "Removing a library from a device"; ADR 0005),
//! and the audio files the user deletes (`DeleteFiles`: a track's, an
//! album's, an artist's, a tag's, the library's).
//!
//! Irreversible, so it is careful: it deletes nothing unless every library
//! still recorded can be read (one whose catalog file does not exist uses
//! nothing), never touches a `Downloading` row, and only
//! deletes files directly inside the app's own folders.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::time::Duration;

use tape_catalog::Catalog;
use tape_core::ops::BlobId as OpBlobId;
use tape_core::{BlobId as BlobText, TrackId, TrackQuery};
use tape_storage::{Status, Storage, StoredFile};

use crate::library_storage::LibraryStorageService;
use crate::managers::ConfigStore;
use crate::modes::app::AppState;
use crate::{AppError, AppResult, DownloadScope};

/// What a sweep did.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Cleanup {
    pub(crate) deleted: usize,
    pub(crate) bytes: u64,
    /// Files that could not be deleted: their rows stay.
    pub(crate) failed: usize,
    /// Rows whose file is not in the app's folders: row and file stay.
    pub(crate) outside: usize,
    /// Why nothing was deleted, if a library could not be read.
    pub(crate) refused: Option<String>,
}

/// Delete the files (and thumbnails, and rows) of the `Present` and
/// `Missing` rows that no recorded library uses. The libraries are those
/// the config store still records: forget the left one first.
pub(crate) async fn delete_unreferenced(
    config: &ConfigStore,
    files: &Storage,
    paths: &dyn LibraryStorageService,
) -> Cleanup {
    let cleanup = sweep(config, files, paths).await;
    match &cleanup.refused {
        Some(reason) => eprintln!("[tape-app] cleanup: nothing deleted: {reason}"),
        None => eprintln!(
            "[tape-app] cleanup: {} files deleted ({} bytes), {} failed, {} outside the app's folders kept",
            cleanup.deleted, cleanup.bytes, cleanup.failed, cleanup.outside
        ),
    }
    cleanup
}

fn refuse(reason: String) -> Cleanup {
    Cleanup {
        refused: Some(reason),
        ..Cleanup::default()
    }
}

/// Of `blobs`, those that a library recorded on the device uses, except the
/// one whose id is `except`. An error (as a message) if one cannot be read:
/// then nothing can be said.
async fn used_by_libraries(
    config: &ConfigStore,
    blobs: &[BlobText],
    except: Option<&str>,
) -> Result<HashSet<BlobText>, String> {
    let libraries = config
        .libraries()
        .await
        .map_err(|error| format!("cannot list the libraries: {}", error.message))?;
    let mut used: HashSet<BlobText> = HashSet::new();
    for library in libraries {
        if except == Some(library.library_id.as_str()) {
            continue;
        }
        // A record whose catalog was never written (an interrupted join or
        // creation) uses no file.
        let catalog = match Catalog::open(library.db_path.clone()).await {
            Err(tape_catalog::CatalogError::NotFound(_)) => continue,
            opened => opened,
        }
        .map_err(|error| {
            format!(
                "cannot open the library {} ({}): {error:?}",
                library.name,
                library.db_path.display()
            )
        })?;
        let among = catalog
            .used_among(blobs)
            .await
            .map_err(|error| format!("cannot read the library {}: {error:?}", library.name))?;
        used.extend(among);
    }
    Ok(used)
}

/// How long to wait for cancelled downloads to stop before deleting.
const DOWNLOADS_STOP: Duration = Duration::from_secs(5);
/// `ReleasedFile` operations written in one batch, at most.
const RELEASE_BATCH: usize = 500;

/// The track playing, if any.
pub(crate) fn playing(state: &AppState) -> Option<TrackId> {
    let playback = state.audio.current()?;
    let current = playback.state().borrow().current?;
    Some(TrackId::from(current))
}

/// The user deletes the audio files of `scope`'s tracks from this device
/// (`DeleteFiles`), to free space or to download them again; the tracks
/// stay, on the members that have their files. A file no other member has
/// is deleted too: the UI warned first (`plan_removal`).
///
/// Refuses, with nothing changed, if the scope's downloads do not stop or a
/// library cannot be read. Keeps, and counts, the file of the track playing,
/// those another library on the device uses, and those outside the app's
/// folders. The outcome is the downloads' message; for one track, a file
/// kept is refused with the reason instead. Files that could not be deleted
/// keep their row and report, and fail the command.
pub(crate) async fn delete_files(state: &AppState, scope: DownloadScope) -> AppResult<()> {
    let one = matches!(scope, DownloadScope::Track(_));
    state.update_status(|status| status.last_error = None);
    if !one {
        state.publish_downloads(|view| view.message = Some("Deleting downloaded files…".into()));
    }
    let result = delete(state, &scope).await;
    if !one {
        let message = result.as_ref().ok().map(Removal::message);
        state.publish_downloads(|view| view.message = message);
    }
    let removal = result?;
    if let Some(first) = removal.failed.first() {
        return Err(AppError::new(format!(
            "{} files could not be deleted: {first}",
            removal.failed.len()
        )));
    }
    if one && removal.deleted == 0 {
        return Err(AppError::new(removal.why_kept()));
    }
    Ok(())
}

/// What `delete_files` did.
#[derive(Debug, Default)]
struct Removal {
    deleted: usize,
    bytes: u64,
    playing: usize,
    shared: usize,
    outside: usize,
    failed: Vec<String>,
}

impl Removal {
    fn message(&self) -> String {
        let mut message = match self.deleted {
            0 => "No downloaded file to delete.".to_owned(),
            deleted => format!(
                "Deleted {deleted} downloaded files ({:.1} MB).",
                self.bytes as f64 / 1_000_000.0
            ),
        };
        for (count, why) in [
            (self.playing, "playing"),
            (self.shared, "another library on this device uses"),
            (self.outside, "outside the app's folders"),
        ] {
            if count > 0 {
                message.push_str(&format!(" Kept {count}: {why}."));
            }
        }
        message
    }

    /// Why one track's file was not deleted.
    fn why_kept(&self) -> String {
        if self.playing > 0 {
            "This track is playing".to_owned()
        } else if self.shared > 0 {
            "Another library on this device uses this file".to_owned()
        } else if self.outside > 0 {
            "This file is not in the app's folders, so the app does not delete it".to_owned()
        } else {
            "This file is not on this device".to_owned()
        }
    }
}

async fn delete(state: &AppState, scope: &DownloadScope) -> AppResult<Removal> {
    let library = &state.library;
    let catalog_error = |error| AppError::new(format!("catalog error: {error:?}"));
    let storage_error = |error| AppError::new(format!("storage error: {error}"));

    // The scope's tracks, by audio file.
    let rows = library
        .catalog
        .track_view_rows(TrackQuery {
            filter: crate::downloads::scope_filter(scope),
            ..TrackQuery::new()
        })
        .await
        .map_err(catalog_error)?;
    let mut tracks_of: HashMap<BlobText, Vec<TrackId>> = HashMap::new();
    for row in rows {
        if let Some(blob) = row.blob_id {
            tracks_of.entry(blob).or_default().push(row.track_id);
        }
    }
    let blobs: Vec<OpBlobId> = (tracks_of.keys())
        .filter_map(|blob| OpBlobId::try_from(blob).ok())
        .collect();

    // None of them may become `present` (and reported) while it deletes.
    if let Some(downloads) = &state.network.downloads {
        let stopped = tokio::time::timeout(DOWNLOADS_STOP, downloads.cancel(blobs.clone()));
        if stopped.await.is_err() {
            return Err(AppError::new(
                "Downloads are still stopping; nothing was deleted. Try again in a moment.",
            ));
        }
    }
    // The command guard keeps the player still until the end.
    let guard = state.audio.command_guard().await?;
    let playing_blob = match playing(state) {
        Some(track) => (library.catalog.track(&track).await)
            .map_err(catalog_error)?
            .map(|track| track.blob_id),
        None => None,
    };

    let mut removal = Removal::default();
    let mut files: Vec<(StoredFile, BlobText)> = Vec::new();
    let mut present: Vec<StoredFile> = (library.files.get_many(&blobs).await)
        .map_err(storage_error)?
        .into_values()
        .filter(|row| row.status == Status::Present)
        .collect();
    present.sort_by_key(|row| row.blob.0);
    for row in present {
        let blob = BlobText::from(row.blob);
        if playing_blob.as_ref() == Some(&blob) {
            removal.playing += 1;
        } else if !in_app_folders(&row.path, &blob, library.storage.as_ref()) {
            removal.outside += 1;
        } else {
            files.push((row, blob));
        }
    }
    let candidates: Vec<BlobText> = files.iter().map(|(_, blob)| blob.clone()).collect();
    let shared = used_by_libraries(
        &state.network.config_store,
        &candidates,
        Some(&library.info.library_id),
    )
    .await
    .map_err(|reason| AppError::new(format!("Cannot check the other libraries: {reason}")))?;
    files.retain(|(_, blob)| {
        if shared.contains(blob) {
            removal.shared += 1;
            return false;
        }
        true
    });
    if files.is_empty() {
        return Ok(removal);
    }

    // Before deleting: a crash in between leaves a file reported absent
    // while it is there, and the next opening reports it again. A failed
    // batch is reported again.
    let released: Vec<BlobText> = files.iter().map(|(_, blob)| blob.clone()).collect();
    for batch in released.chunks(RELEASE_BATCH) {
        if let Err(error) = library.catalog.released_files(batch.to_vec()).await {
            crate::file_reports::report_present(library, released.clone()).await;
            return Err(catalog_error(error));
        }
    }
    let rows: Vec<StoredFile> = files.into_iter().map(|(row, _)| row).collect();
    let (deleted, failed) = tokio::task::spawn_blocking(move || {
        let mut deleted = Vec::new();
        let mut failed = Vec::new();
        for file in rows {
            match std::fs::remove_file(&file.path) {
                Ok(()) => deleted.push(file),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => deleted.push(file),
                Err(error) => failed.push((file, error.to_string())),
            }
        }
        (deleted, failed)
    })
    .await
    .map_err(|error| AppError::new(format!("cannot delete the files: {error}")))?;

    if !failed.is_empty() {
        let blobs = failed
            .iter()
            .map(|(file, _)| BlobText::from(file.blob))
            .collect();
        crate::file_reports::report_present(library, blobs).await;
    }
    removal.failed = failed
        .iter()
        .map(|(file, error)| format!("{}: {error}", file.path.display()))
        .collect();
    removal.deleted = deleted.len();
    removal.bytes = deleted.iter().map(|file| file.size).sum();
    // Not `Missing`: the files are not downloaded, which is no problem.
    let removed: Vec<OpBlobId> = deleted.iter().map(|file| file.blob).collect();
    library
        .files
        .remove_many(&removed)
        .await
        .map_err(storage_error)?;

    // The player may hold the path of an upcoming item prepared before:
    // forgetting the tracks rebuilds its window without them, as for a file
    // found missing.
    if let Some(playback) = guard.live().await {
        for file in &deleted {
            for track in &tracks_of[&BlobText::from(file.blob)] {
                if let Ok(track) = tape_core::ops::TrackId::try_from(track) {
                    playback.command(tape_player::Command::Forget(track)).await;
                }
            }
        }
        crate::controllers::app::playback::publish(state).await?;
    }
    drop(guard);
    crate::controllers::app::catalog::reload(state).await?;
    Ok(removal)
}

async fn sweep(
    config: &ConfigStore,
    files: &Storage,
    paths: &dyn LibraryStorageService,
) -> Cleanup {
    let mut candidates: Vec<StoredFile> = Vec::new();
    for status in [Status::Present, Status::Missing] {
        match files.with_status(status).await {
            Ok(rows) => candidates.extend(rows),
            Err(error) => return refuse(format!("cannot read the files: {error}")),
        }
    }
    if candidates.is_empty() {
        return Cleanup::default();
    }
    let blobs: Vec<BlobText> = candidates
        .iter()
        .map(|file| BlobText::from(file.blob))
        .collect();

    let used = match used_by_libraries(config, &blobs, None).await {
        Ok(used) => used,
        Err(reason) => return refuse(reason),
    };

    let mut cleanup = Cleanup::default();
    for file in candidates {
        let blob = BlobText::from(file.blob);
        if used.contains(&blob) {
            continue;
        }
        if !in_app_folders(&file.path, &blob, paths) {
            eprintln!(
                "[tape-app] cleanup: keeping {}: not in the app's folders",
                file.path.display()
            );
            cleanup.outside += 1;
            continue;
        }
        match tokio::fs::remove_file(&file.path).await {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                eprintln!(
                    "[tape-app] cleanup: cannot delete {}: {error}",
                    file.path.display()
                );
                cleanup.failed += 1;
                continue;
            }
        }
        for spec in paths.artwork_thumbnail_specs() {
            let thumbnail = paths.artwork_thumbnail_path(&blob, spec);
            if let Err(error) = tokio::fs::remove_file(&thumbnail).await
                && error.kind() != std::io::ErrorKind::NotFound
            {
                eprintln!(
                    "[tape-app] cleanup: cannot delete {}: {error}",
                    thumbnail.display()
                );
            }
        }
        match files.remove(file.blob).await {
            Ok(()) => {
                cleanup.deleted += 1;
                cleanup.bytes += file.size;
            }
            Err(error) => {
                eprintln!("[tape-app] cleanup: cannot forget {blob:?}: {error}");
                cleanup.failed += 1;
            }
        }
    }
    cleanup
}

/// Whether `path` is directly inside the folder the app puts the audio, or
/// the cover, of `blob` in. Compared as written, not resolved: anything
/// else (a user's file, a path with `..`) is not the app's.
fn in_app_folders(path: &Path, blob: &BlobText, paths: &dyn LibraryStorageService) -> bool {
    let Some(parent) = path.parent() else {
        return false;
    };
    [
        paths.audio_path(blob, None),
        paths.artwork_original_path(blob, None),
    ]
    .iter()
    .any(|app_path| app_path.parent() == Some(parent))
}
