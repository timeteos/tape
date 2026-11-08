//! Deleting the files no library on the device uses, when the device has
//! left a library (ADR 0003, "Removing a library from a device"; ADR 0005).
//!
//! Irreversible, so it is careful: it deletes nothing unless every library
//! still recorded can be read, never touches a `Downloading` row, and only
//! deletes files directly inside the app's own folders.

use std::collections::HashSet;
use std::path::Path;

use tape_catalog::Catalog;
use tape_core::ops::BlobId as OpBlobId;
use tape_core::{BlobId as BlobText, TrackId};
use tape_storage::{Status, Storage, StoredFile};

use crate::library_storage::LibraryStorageService;
use crate::managers::ConfigStore;
use crate::modes::app::AppState;
use crate::{AppError, AppResult};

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
        let catalog = Catalog::open(library.db_path.clone())
            .await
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

/// The user deletes the audio file of a track from this device (ADR 0001,
/// `ReleasedFile`). The track stays in the library. Refuses, with nothing
/// changed, unless the file is here, not playing, in the app's folders and
/// used by no other library recorded on the device.
pub(crate) async fn delete_track_file(state: &AppState, track_id: &TrackId) -> AppResult<()> {
    let library = &state.library;
    let catalog_error = |error| AppError::new(format!("catalog error: {error:?}"));
    let track = library
        .catalog
        .track(track_id)
        .await
        .map_err(catalog_error)?
        .ok_or_else(|| AppError::new("this track is not in the library"))?;
    let blob = track.blob_id;
    let not_here = || AppError::new("This file is not on this device");
    let op_blob = OpBlobId::try_from(&blob).map_err(|_| not_here())?;
    let row = library
        .files
        .get(op_blob)
        .await
        .map_err(|error| AppError::new(format!("storage error: {error}")))?
        .filter(|row| row.status == Status::Present)
        .ok_or_else(not_here)?;

    // The command guard keeps the player still while it is looked at.
    let guard = state.audio.command_guard().await?;
    let sharing = library
        .catalog
        .tracks_with_blob(&blob)
        .await
        .map_err(catalog_error)?;
    let playing = state.audio.current().and_then(|playback| {
        let current = playback.state().borrow().current?;
        Some(TrackId::from(current))
    });
    if playing.is_some_and(|current| sharing.contains(&current)) {
        return Err(AppError::new("This track is playing"));
    }

    if !in_app_folders(&row.path, &blob, library.storage.as_ref()) {
        return Err(AppError::new(
            "This file is not in the app's folders, so the app does not delete it",
        ));
    }

    let used = used_by_libraries(
        &state.network.config_store,
        std::slice::from_ref(&blob),
        Some(&library.info.library_id),
    )
    .await
    .map_err(|reason| AppError::new(format!("Cannot check the other libraries: {reason}")))?;
    if used.contains(&blob) {
        return Err(AppError::new(
            "Another library on this device uses this file",
        ));
    }

    // Before deleting: a crash in between leaves the file reported absent
    // while it is there, and the next opening reports it again.
    library
        .catalog
        .released_file(&blob)
        .await
        .map_err(catalog_error)?;
    match tokio::fs::remove_file(&row.path).await {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => {
            crate::file_reports::report_present(library, vec![blob]).await;
            return Err(AppError::new(format!(
                "Cannot delete {}: {error}",
                row.path.display()
            )));
        }
    }
    // Not `Missing`: the file is not downloaded, which is no problem.
    library
        .files
        .remove(op_blob)
        .await
        .map_err(|error| AppError::new(format!("storage error: {error}")))?;

    // The player may hold the path of an upcoming item prepared before:
    // forgetting the track rebuilds its window without it, as for a file
    // found missing.
    if let Some(playback) = guard.live().await {
        for id in sharing {
            if let Ok(track) = tape_core::ops::TrackId::try_from(&id) {
                playback.command(tape_player::Command::Forget(track)).await;
            }
        }
        crate::controllers::app::playback::publish(state).await?;
    }
    drop(guard);
    crate::controllers::app::catalog::reload(state).await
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
