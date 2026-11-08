//! Telling the other devices which audio files this one has (ADR 0001,
//! section 4, `AcquiredFile`).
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
use tape_core::ops::BlobId as OpBlobId;
use tape_storage::Status;
use tokio::runtime::Handle;
use tokio::sync::broadcast::error::{RecvError, TryRecvError};

use crate::modes::app::AppState;
use crate::{AppCommand, CommandSender, Library};

/// Reports written in one operation batch, at most.
const REPORT_BATCH: usize = 500;

/// Report the `blobs` the device has and the library has not been told of.
/// Returns how many were written.
pub(crate) async fn report_present(library: &Library, blobs: Vec<BlobId>) -> usize {
    match write_reports(library, blobs).await {
        Ok(written) => written,
        Err(message) => {
            eprintln!("[tape-app] cannot report files: {message}");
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
    let ids: Vec<(OpBlobId, BlobId)> = unreported
        .into_iter()
        .filter_map(|blob| Some((OpBlobId::try_from(&blob).ok()?, blob)))
        .collect();
    let ops_ids: Vec<OpBlobId> = ids.iter().map(|(id, _)| *id).collect();
    let rows = library
        .files
        .get_many(&ops_ids)
        .await
        .map_err(|error| error.to_string())?;
    let present: Vec<BlobId> = ids
        .into_iter()
        .filter(|(id, _)| {
            rows.get(id)
                .is_some_and(|row| row.status == Status::Present)
        })
        .map(|(_, blob)| blob)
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
            eprintln!("[tape-app] cannot list unreported files: {error:?}");
            0
        }
    }
}

/// For the open library: catch up (without delaying the opening), then
/// report each file a download finishes. The views are refreshed after
/// reports are written: the sync loop only does it for operations received.
pub(crate) fn start_file_reports(
    state: &AppState,
    runtime: &Handle,
    commands: CommandSender<AppCommand>,
) {
    // Subscribed before the task starts: no file finishing meanwhile is lost.
    let mut finished = state.network.finished.subscribe();
    let library = state.library.clone();
    state.spawn_session_task(runtime, async move {
        let mut written = catch_up(&library).await;
        loop {
            if written > 0 {
                let _ = commands.dispatch(AppCommand::RefreshLibrary);
            }
            written = match finished.recv().await {
                Ok(first) => {
                    let mut batch = vec![BlobId::from(first)];
                    // What is already there goes in the same write.
                    let mut lagged = false;
                    loop {
                        match finished.try_recv() {
                            Ok(blob) => batch.push(BlobId::from(blob)),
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
                Err(RecvError::Lagged(_)) => catch_up(&library).await,
                Err(RecvError::Closed) => return,
            };
        }
    });
}
