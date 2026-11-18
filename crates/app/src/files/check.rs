//! Files gone from the disk, found after the fact. Views show a file as
//! here when its storage row says so, without looking at the disk on each
//! page; once a view is published, the files it shows as here are checked on
//! a blocking thread, and a file gone is recorded missing by
//! `Storage::locate`, which publishes the views again. Opening a file
//! (playback, export) goes through `Storage::locate` as well, so it never
//! trusts a stale row.

use std::path::PathBuf;

use tape_core::BlobId;

use crate::state::app::AppState;
use crate::{CatalogViewModel, FileStatus, TrackRowViewModel};

/// The audio files `view` shows as on this device.
pub(crate) fn shown_local_files(view: &CatalogViewModel) -> Vec<(BlobId, PathBuf)> {
    let rows: &[TrackRowViewModel] = match view {
        CatalogViewModel::Tracks(tracks) => &tracks.rows,
        CatalogViewModel::Album(album) => &album.tracks,
        CatalogViewModel::Albums(_)
        | CatalogViewModel::Artists(_)
        | CatalogViewModel::Artist(_) => &[],
    };
    rows.iter()
        .filter_map(|row| match (&row.blob, &row.file) {
            (Some(blob), FileStatus::Local(path)) => Some((*blob, path.clone())),
            _ => None,
        })
        .collect()
}

/// Checks the files of the views published, the latest only.
pub(crate) async fn check_shown_files(state: AppState) {
    loop {
        let Some(files) = state.projections().files_to_check().await else {
            continue;
        };
        let gone = tokio::task::spawn_blocking(move || {
            files
                .into_iter()
                .filter(|(_, path)| !path.exists())
                .map(|(blob, _)| blob)
                .collect::<Vec<_>>()
        })
        .await
        .unwrap_or_default();
        let mut changed = false;
        for blob in gone {
            // `locate` records it missing, if its row still says present.
            match state.library.files.locate(blob).await {
                Ok(None) => changed = true,
                Ok(Some(_)) => {}
                Err(error) => log::warn!("could not check a file: {error}"),
            }
        }
        if changed {
            state.data_changed();
        }
    }
}
