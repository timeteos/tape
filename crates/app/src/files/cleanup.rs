//! Deleting the files no library on the device uses, when the device has
//! left a library (ADR 0003, "Removing a library from a device"; ADR 0005),
//! and the audio files the user deletes (`DeleteFiles`: a track's, an
//! album's, an artist's, a tag's, the library's), or of the tracks the user
//! deletes (`DeleteTracks`).
//!
//! Irreversible, so it is careful: it deletes nothing unless every library
//! still recorded can be read (one whose catalog file does not exist uses
//! nothing), never touches a `Downloading` row, and only
//! deletes files directly inside the app's own folders. The one exception:
//! a deletion the user asks for does not check a library made by another
//! version of the app, which this build cannot open at all (it must be
//! recreated), and warns that it did not.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::Path;

use tape_catalog::Catalog;
use tape_core::ops::MAX_FILES_PER_OPERATION;
use tape_core::{BlobId, LibraryId, TrackFilter, TrackId};
use tape_storage::{Status, Storage, StoredFile};

use crate::files::{auto_download::wanted_tracks, downloads::scope_filter};
use crate::state::app::AppState;
use crate::store::ConfigStore;
use crate::store::library_storage::LibraryStorageService;
use crate::{AppError, AppResult, DownloadScope, RemovalPlan};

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
        Some(reason) => log::warn!("cleanup: nothing deleted: {reason}"),
        None => log::info!(
            "cleanup: {} files deleted ({} bytes), {} failed, {} outside the app's folders kept",
            cleanup.deleted,
            cleanup.bytes,
            cleanup.failed,
            cleanup.outside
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

/// What the other libraries on the device use, of some files.
#[derive(Debug, Default)]
struct Used {
    blobs: HashSet<BlobId>,
    /// The names of the libraries made by another version of the app, not
    /// checked (`OtherVersions::Skip`).
    unchecked: BTreeSet<String>,
}

/// What to do with a library made by another version of the app, whose
/// catalog this build cannot open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OtherVersions {
    /// It cannot be read: nothing can be said (the sweep).
    Refuse,
    /// Not checked, and named: a deletion the user asked for.
    Skip,
}

/// Of `blobs`, those that a library recorded on the device uses, except the
/// one whose id is `except`. An error (as a message) if one cannot be read:
/// then nothing can be said. A library of another version is skipped instead
/// with `OtherVersions::Skip`.
async fn used_by_libraries(
    config: &ConfigStore,
    blobs: &[BlobId],
    except: Option<&LibraryId>,
    other_versions: OtherVersions,
) -> Result<Used, String> {
    let mut used = Used::default();
    if blobs.is_empty() {
        return Ok(used);
    }
    let libraries = config
        .libraries()
        .await
        .map_err(|error| format!("cannot list the libraries: {error}"))?;
    for library in libraries {
        if except == Some(&library.library_id) {
            continue;
        }
        // A record whose catalog was never written (an interrupted join or
        // creation) uses no file.
        let catalog = match Catalog::open(library.db_path.clone()).await {
            Err(tape_catalog::CatalogError::NotFound(_)) => continue,
            Err(tape_catalog::CatalogError::Schema(reason))
                if other_versions == OtherVersions::Skip =>
            {
                log::warn!(
                    "not checking the library {} ({}), of another version: {reason}",
                    library.name,
                    library.db_path.display()
                );
                used.unchecked.insert(library.name);
                continue;
            }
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
        used.blobs.extend(among);
    }
    Ok(used)
}

/// The warning for the libraries a deletion did not check, if any.
fn unchecked_warning(unchecked: &BTreeSet<String>) -> Option<String> {
    let names: Vec<String> = unchecked.iter().map(|name| format!("“{name}”")).collect();
    let (names, them) = match names.as_slice() {
        [] => return None,
        [one] => (format!("the library {one}"), "it"),
        [rest @ .., last] => (
            format!("the libraries {} and {last}", rest.join(", ")),
            "them",
        ),
    };
    Some(format!(
        "Files were deleted without checking {names}: an older version of Tape made {them}, \
         and this one cannot open {them}. Recreate or remove {them}."
    ))
}

/// Files deleted per round, each round written (one `ReleasedFiles`),
/// deleted and shown before the next: the rows and counts follow a long
/// removal.
const DELETE_CHUNK: usize = MAX_FILES_PER_OPERATION;

/// The track playing, if any.
pub(crate) fn playing(state: &AppState) -> Option<TrackId> {
    let current = state.playback.state().borrow().current?;
    Some(TrackId::from(current))
}

/// The user deletes the audio files of `scope`'s tracks from this device
/// (`DeleteFiles`), to free space or to download them again; the tracks
/// stay, on the members that have their files. A file no other member has
/// is deleted too: the UI warned first (`plan_removal`).
///
/// Keeps the file of the track playing, those kept by automatic downloads,
/// those another library on the device uses, and those outside the app's
/// folders. Cancels downloads for the scope's audio except for blobs kept by
/// automatic downloads. Refuses the deletion if a library cannot be read,
/// except one of another version: not checked, with a warning. The outcome is
/// the downloads' message. For one track, a file kept is refused with the
/// reason instead. Files that could not be deleted keep their row and report,
/// and fail the command.
pub(crate) async fn delete_files(state: &AppState, scope: DownloadScope) -> AppResult<()> {
    let one = matches!(scope, DownloadScope::Track(_));
    state.update_status(|status| status.last_error = None);
    state.publish_downloads(|view| {
        view.removing = Some(scope.clone());
        if !one {
            view.message = Some("Deleting downloaded files…".into());
        }
    });
    let result = delete(state, &scope).await;
    let message = result.as_ref().ok().map(Removal::message);
    state.publish_downloads(|view| {
        view.removing = None;
        if !one {
            view.message = message;
        }
    });
    if let Some(warning) =
        (result.as_ref().ok()).and_then(|removal| unchecked_warning(&removal.unchecked))
    {
        state.publish_warning(warning);
    }
    let removal = result?;
    if let Some(first) = removal.failed.first() {
        return Err(AppError::Failed(format!(
            "{} files could not be deleted: {first}",
            removal.failed.len()
        )));
    }
    if one && removal.deleted == 0 {
        return Err(AppError::Invalid(removal.why_kept()));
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
    auto_kept: Vec<BlobId>,
    outside: usize,
    failed: Vec<String>,
    /// Libraries of another version, not checked: [`unchecked_warning`].
    unchecked: BTreeSet<String>,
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
            (self.auto_kept.len(), "automatic downloads keep them"),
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
        } else if !self.auto_kept.is_empty() {
            "Automatic downloads keep this track on this device".to_owned()
        } else if self.outside > 0 {
            "This file is not in the app's folders, so the app does not delete it".to_owned()
        } else {
            "This file is not on this device".to_owned()
        }
    }
}

/// The scope's tracks, and the tracks of each audio file they have.
async fn scope_tracks(
    state: &AppState,
    filter: TrackFilter,
) -> AppResult<(Vec<TrackId>, HashMap<BlobId, Vec<TrackId>>)> {
    let rows = state.library.catalog.track_audio(&filter).await?;
    let ids = rows.iter().map(|(track, _)| track.clone()).collect();
    let mut tracks_of: HashMap<BlobId, Vec<TrackId>> = HashMap::new();
    for (track, blob) in rows {
        if let Some(blob) = blob {
            tracks_of.entry(blob).or_default().push(track);
        }
    }
    Ok((ids, tracks_of))
}

pub(crate) async fn plan_removal(
    state: &AppState,
    scope: &DownloadScope,
) -> AppResult<RemovalPlan> {
    let playing = playing(state);
    let wanted = wanted_tracks(state);
    let counts = state
        .library
        .catalog
        .removal_counts(&scope_filter(scope), wanted.as_ref(), playing.as_ref())
        .await?;
    Ok(RemovalPlan {
        scope_tracks: counts.scope_tracks,
        local_tracks: counts.local_tracks,
        tracks: counts.tracks,
        bytes: counts.bytes,
        last_copies: counts.last_copies,
        auto_kept: counts.auto_kept,
        playing: playing.filter(|_| counts.playing),
    })
}

async fn delete(state: &AppState, scope: &DownloadScope) -> AppResult<Removal> {
    let _preferences = state.auto_download.preferences.lock().await;
    let filter = scope_filter(scope);
    let wanted = wanted_tracks(state);
    let auto_kept = match wanted {
        Some(wanted) => {
            state
                .library
                .catalog
                .audio_kept_for_download(&filter, &wanted)
                .await?
        }
        None => HashSet::new(),
    };
    let (_, tracks_of) = scope_tracks(state, filter).await?;
    cancel_downloads(
        state,
        tracks_of
            .keys()
            .filter(|blob| !auto_kept.contains(blob))
            .copied(),
    )
    .await;
    let playing = match playing(state) {
        Some(id) => state
            .library
            .catalog
            .track(&id)
            .await?
            .map(|track| track.blob_id),
        None => None,
    };
    let (kept, files) = removable_audio(state, &tracks_of, playing, &auto_kept).await?;
    delete_audio(state, &tracks_of, kept, files).await
}

/// None of them becomes `present` (and reported) after this: a cancelled
/// download is abandoned however it ends, and only `present` rows go.
async fn cancel_downloads(state: &AppState, blobs: impl Iterator<Item = BlobId>) {
    if let Some(network) = &state.device.network {
        network.downloads.cancel(blobs.collect()).await;
    }
}

/// The user deletes the tracks of `scope` from the library, for every
/// device (`DeleteTracks`). The `DeleteTrack` operations are written and the
/// player forgets the tracks, whatever becomes of their files. Then the
/// audio files no remaining track of this library and no other library on
/// the device has are dealt with: their downloads cancelled, and they are
/// deleted from this device with the safety rules of `delete_files`, except
/// that none is kept for being played. The covers stay in the storage;
/// nothing sweeps them.
pub(crate) async fn delete_tracks(state: &AppState, scope: DownloadScope) -> AppResult<()> {
    let (ids, tracks_of) = scope_tracks(state, scope_filter(&scope)).await?;
    state.library.catalog.delete_tracks(&ids).await?;
    for track in &ids {
        if let Ok(track) = tape_core::ops::TrackId::try_from(track) {
            state
                .playback
                .command(tape_player::Command::Forget(track))
                .await;
        }
    }
    let removal = delete_unused_audio(state, tracks_of).await;
    state.data_changed();
    let removal = removal?;
    if let Some(warning) = unchecked_warning(&removal.unchecked) {
        state.publish_warning(warning);
    }
    match removal.failed.first() {
        Some(first) => Err(AppError::Failed(format!(
            "A file could not be deleted: {first}"
        ))),
        None => Ok(()),
    }
}

/// The files of deleted tracks: those still used keep their download and
/// their file.
async fn delete_unused_audio(
    state: &AppState,
    mut tracks_of: HashMap<BlobId, Vec<TrackId>>,
) -> AppResult<Removal> {
    let library = &state.library;
    // An import that placed one of them writes its track first.
    let _unused_files = state.device.unused_files.lock().await;
    let blobs: Vec<BlobId> = tracks_of.keys().copied().collect();
    let Used {
        blobs: mut used,
        unchecked,
    } = used_by_libraries(
        &state.device.store,
        &blobs,
        Some(&library.info.library_id),
        OtherVersions::Skip,
    )
    .await
    .map_err(|reason| AppError::Failed(format!("Cannot check the other libraries: {reason}")))?;
    used.extend(library.catalog.used_among(&blobs).await?);
    tracks_of.retain(|blob, _| !used.contains(blob));
    cancel_downloads(state, tracks_of.keys().copied()).await;
    let (mut kept, files) = removable_audio(state, &tracks_of, None, &HashSet::new()).await?;
    kept.unchecked.extend(unchecked);
    delete_audio(state, &tracks_of, kept, files).await
}

/// The present files that can be removed, along with what keeps the others.
async fn removable_audio(
    state: &AppState,
    tracks_of: &HashMap<BlobId, Vec<TrackId>>,
    playing: Option<BlobId>,
    auto_kept: &HashSet<BlobId>,
) -> AppResult<(Removal, Vec<StoredFile>)> {
    let library = &state.library;
    let blobs: Vec<_> = tracks_of.keys().copied().collect();
    let mut removal = Removal::default();
    let mut files = Vec::new();
    let present = (library.files.get_many(&blobs).await)
        .map_err(|error| AppError::Storage(format!("storage error: {error}")))?
        .into_values()
        .filter(|row| row.status == Status::Present);
    for row in present {
        let blob = row.blob;
        if playing == Some(blob) {
            removal.playing += 1;
        } else if auto_kept.contains(&blob) {
            removal.auto_kept.push(blob);
        } else if !in_app_folders(&row.path, &blob, library.storage.as_ref()) {
            removal.outside += 1;
        } else {
            files.push(row);
        }
    }
    let candidates: Vec<_> = files.iter().map(|file| file.blob).collect();
    let shared = used_by_libraries(
        &state.device.store,
        &candidates,
        Some(&library.info.library_id),
        OtherVersions::Skip,
    )
    .await
    .map_err(|reason| AppError::Failed(format!("Cannot check the other libraries: {reason}")))?;
    removal.unchecked = shared.unchecked;
    files.retain(|file| {
        if shared.blobs.contains(&file.blob) {
            removal.shared += 1;
            return false;
        }
        true
    });
    Ok((removal, files))
}

async fn delete_audio(
    state: &AppState,
    tracks_of: &HashMap<BlobId, Vec<TrackId>>,
    mut removal: Removal,
    files: Vec<StoredFile>,
) -> AppResult<Removal> {
    if files.is_empty() {
        return Ok(removal);
    }
    let library = &state.library;
    let mut files = files.into_iter();
    loop {
        let chunk: Vec<StoredFile> = files.by_ref().take(DELETE_CHUNK).collect();
        if chunk.is_empty() {
            break;
        }
        // Before deleting: a crash in between leaves a file reported absent
        // while it is there, and the next opening reports it again. Until
        // their rows are gone, nothing marks the files on this device again.
        let released: Vec<_> = chunk.iter().map(|file| file.blob).collect();
        let held = state.arrivals.hold().await;
        library.catalog.released_files(released.clone()).await?;
        state.arrivals.forget(&released);
        let (chunk_deleted, failed) = tokio::task::spawn_blocking(move || {
            let mut deleted = Vec::new();
            let mut failed = Vec::new();
            for file in chunk {
                match std::fs::remove_file(&file.path) {
                    Ok(()) => deleted.push(file),
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                        deleted.push(file)
                    }
                    Err(error) => failed.push((file, error.to_string())),
                }
            }
            (deleted, failed)
        })
        .await
        .map_err(|error| AppError::Failed(format!("cannot delete the files: {error}")))?;
        // Not `Missing`: the files are not downloaded, which is no problem.
        let removed: Vec<BlobId> = chunk_deleted.iter().map(|file| file.blob).collect();
        library
            .files
            .remove_many(&removed)
            .await
            .map_err(|error| AppError::Storage(format!("storage error: {error}")))?;
        drop(held);
        if !failed.is_empty() {
            let blobs: Vec<BlobId> = failed.iter().map(|(file, _)| file.blob).collect();
            crate::files::arrivals::found_present(state, &blobs).await;
        }
        removal.failed.extend(
            (failed.iter()).map(|(file, error)| format!("{}: {error}", file.path.display())),
        );
        removal.deleted += chunk_deleted.len();
        removal.bytes += chunk_deleted.iter().map(|file| file.size).sum::<u64>();
        // The rows, and the counts of the tags and the library.
        state.files_changed();
        // The player may hold the path of an upcoming item prepared before:
        // forgetting the tracks rebuilds its window without them, as for a
        // file found missing. Per round, so that a later failing round does
        // not leave these deleted files in the player.
        for file in &chunk_deleted {
            for track in &tracks_of[&file.blob] {
                if let Ok(track) = tape_core::ops::TrackId::try_from(track) {
                    state
                        .playback
                        .command(tape_player::Command::Forget(track))
                        .await;
                }
            }
        }
    }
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
    let blobs: Vec<BlobId> = candidates.iter().map(|file| file.blob).collect();

    let used = match used_by_libraries(config, &blobs, None, OtherVersions::Refuse).await {
        Ok(used) => used.blobs,
        Err(reason) => return refuse(reason),
    };

    let mut cleanup = Cleanup::default();
    let specs = paths.artwork_thumbnail_specs();
    let mut doomed = Vec::new();
    for file in candidates {
        let blob = file.blob;
        if used.contains(&blob) {
            continue;
        }
        if !in_app_folders(&file.path, &blob, paths) {
            log::debug!(
                "cleanup: keeping {}: not in the app's folders",
                file.path.display()
            );
            cleanup.outside += 1;
            continue;
        }
        let thumbnails: Vec<_> = (specs.iter())
            .map(|spec| paths.artwork_thumbnail_path(&blob, *spec))
            .collect();
        doomed.push((file, thumbnails));
    }

    // All the files in one blocking task, not one per file (Tokio's advice
    // for many small file operations).
    let deleted = tokio::task::spawn_blocking(move || {
        let mut deleted = Vec::new();
        let mut failed = 0;
        for (file, thumbnails) in doomed {
            if let Err(error) = std::fs::remove_file(&file.path)
                && error.kind() != std::io::ErrorKind::NotFound
            {
                log::warn!("cleanup: cannot delete {}: {error}", file.path.display());
                failed += 1;
                continue;
            }
            for thumbnail in thumbnails {
                let partial = crate::store::library::partial_thumbnail_path(&thumbnail);
                for path in [thumbnail, partial] {
                    if let Err(error) = std::fs::remove_file(&path)
                        && error.kind() != std::io::ErrorKind::NotFound
                    {
                        log::warn!("cleanup: cannot delete {}: {error}", path.display());
                    }
                }
            }
            deleted.push(file);
        }
        (deleted, failed)
    });
    let deleted = match deleted.await {
        Ok((deleted, failed)) => {
            cleanup.failed = failed;
            deleted
        }
        Err(error) => return refuse(format!("cannot delete the files: {error}")),
    };
    for file in &deleted {
        crate::store::library::invalidate_thumbnail(file.blob);
    }
    cleanup.deleted = deleted.len();
    cleanup.bytes = deleted.iter().map(|file| file.size).sum();
    // The files are gone either way. Rows left behind point at nothing: the
    // next sweep finds them absent and removes them then.
    let blobs: Vec<BlobId> = deleted.iter().map(|file| file.blob).collect();
    if let Err(error) = files.remove_many(&blobs).await {
        log::warn!("cleanup: deleted the files but cannot forget their rows: {error}");
    }
    cleanup
}

/// Whether `path` is directly inside the folder the app puts the audio, or
/// the cover, of `blob` in. Compared as written, not resolved: anything
/// else (a user's file, a path with `..`) is not the app's.
fn in_app_folders(path: &Path, blob: &BlobId, paths: &dyn LibraryStorageService) -> bool {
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
