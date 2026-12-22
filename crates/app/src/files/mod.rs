pub(crate) mod arrivals;
pub(crate) mod auto_download;
pub(crate) mod availability;
pub(crate) mod cleanup;
pub(crate) mod downloads;
pub(crate) mod export;
pub(crate) mod images;
pub(crate) mod importer;
pub(crate) mod imports;
#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub(crate) mod loudness;
pub(crate) mod sharing;
#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
pub(crate) mod watch;

use crate::state::app::AppState;
use crate::{AppResult, FileCommand};

/// Run one file command to its end: the files owner's worker calls this for
/// each command, in the order queued.
pub(crate) async fn handle(state: &AppState, command: FileCommand) -> AppResult<()> {
    match command {
        FileCommand::Download(scope) => downloads::download(state, scope).await,
        FileCommand::CancelDownloads(scope) => downloads::cancel(state, &scope).await,
        FileCommand::CancelAllDownloads => {
            downloads::cancel_all(state).await;
            Ok(())
        }
        FileCommand::ClearDownloadFailures => {
            downloads::clear_failures(state);
            Ok(())
        }
        FileCommand::DeleteFiles(scope) => cleanup::delete_files(state, scope).await,
        FileCommand::SetAutoDownloadTag { tag, keep } => {
            auto_download::set_tag(state, &tag, keep).await
        }
        FileCommand::SetAutoDownloadLibrary { keep } => {
            auto_download::set_library(state, keep).await
        }
    }
}
