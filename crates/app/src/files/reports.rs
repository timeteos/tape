//! Telling the other devices which audio files this one has (ADR 0001,
//! section 4, `AcquiredFiles`).
//!
//! - [`report_present`]: the one place that writes the reports. Only files
//!   the open library uses, that the device storage says are `present`, and
//!   that were not reported yet.
//! - [`catch_up`]: reports what the storage already has, e.g. files from
//!   before reports existed.
//! - [`start_file_reports`]: per library session. Catches up, then reports
//!   each file a download finishes.
//!
//! Reporting never fails what triggered it: errors are logged.

use tape_core::BlobId;
use tape_core::ops::MAX_FILES_PER_OPERATION;
use tape_storage::Status;
use tokio::runtime::Handle;
use tokio::sync::broadcast::error::{RecvError, TryRecvError};

use crate::Library;
use crate::files::downloads::RowChange;
use crate::state::app::AppState;

/// Reports written in one batch, at most: one `AcquiredFiles` operation.
const REPORT_BATCH: usize = MAX_FILES_PER_OPERATION;

/// Report the `blobs` the device has and the library has not been told of.
/// Returns how many were written.
pub(crate) async fn report_present(library: &Library, blobs: Vec<BlobId>) -> usize {
    match write_reports(library, blobs).await {
        Ok(written) => written,
        Err(message) => {
            log::warn!("cannot report files: {message}");
            0
        }
    }
}

async fn write_reports(library: &Library, blobs: Vec<BlobId>) -> Result<usize, String> {
    if blobs.is_empty() {
        return Ok(0);
    }
    let unreported = library
        .catalog
        .unreported_among(&blobs)
        .await
        .map_err(|error| format!("{error:?}"))?;
    let rows = library
        .files
        .get_many(&unreported)
        .await
        .map_err(|error| error.to_string())?;
    let present: Vec<BlobId> = unreported
        .into_iter()
        .filter(|blob| {
            rows.get(blob)
                .is_some_and(|row| row.status == Status::Present)
        })
        .collect();
    let mut written = 0;
    for batch in present.chunks(REPORT_BATCH) {
        library
            .catalog
            .acquired_files(batch.to_vec())
            .await
            .map_err(|error| format!("{error:?}"))?;
        written += batch.len();
    }
    Ok(written)
}

/// Report what the storage has and the library has not been told of.
pub(crate) async fn catch_up(library: &Library) -> usize {
    match library.catalog.unreported_blobs().await {
        Ok(blobs) => report_present(library, blobs).await,
        Err(error) => {
            log::warn!("cannot list unreported files: {error:?}");
            0
        }
    }
}

/// For the open library: catch up (without delaying the opening), then
/// report each file a download finishes. The views are refreshed after
/// reports are written: the sync loop only does it for operations received.
pub(crate) fn start_file_reports(state: &AppState, runtime: &Handle) {
    let shown = state.clone();
    // Subscribed before the task starts: no file finishing meanwhile is lost.
    let mut changes = state.device.row_changes.subscribe();
    let library = state.library.clone();
    state.spawn_session_task(runtime, async move {
        let mut written = catch_up(&library).await;
        loop {
            if written > 0 {
                shown.files_changed();
            }
            written = match changes.recv().await {
                Ok(RowChange::Finished(first)) => {
                    let mut batch = vec![first];
                    // What is already there goes in the same write.
                    let mut lagged = false;
                    loop {
                        match changes.try_recv() {
                            Ok(RowChange::Finished(blob)) => batch.push(blob),
                            Ok(_) => {}
                            Err(TryRecvError::Lagged(_)) => lagged = true,
                            Err(TryRecvError::Empty | TryRecvError::Closed) => break,
                        }
                    }
                    if lagged {
                        catch_up(&library).await
                    } else {
                        report_present(&library, batch).await
                    }
                }
                Ok(_) => 0,
                Err(RecvError::Lagged(_)) => catch_up(&library).await,
                Err(RecvError::Closed) => return,
            };
        }
    });
}
