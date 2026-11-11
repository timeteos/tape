//! This device leaves the library (ADR 0001, `RemoveDevice`; ADR 0003,
//! "Removing a library from a device").

use std::time::Duration;

use crate::modes::app::AppState;
use crate::{AppError, AppResult, TapeApp};

/// How long the last sync may take, so that leaving never hangs on a member
/// that is away.
const LAST_SYNC: Duration = Duration::from_secs(5);
/// How long to wait for cancelled downloads to stop.
const DOWNLOADS_STOP: Duration = Duration::from_secs(2);

/// In order: stop what writes files; write the removal of this device;
/// give it, and what is still pending, to the members that can be reached;
/// forget the library on this device; go to setup; delete the library's
/// database; delete the files no library on the device uses.
///
/// Runs in the controller, which handles one command at a time: no library
/// is created or joined, and no file written for one, while it sweeps. The
/// session being closed holds the library's tasks (imports among them), not
/// the controller, so the transition does not wait for it. A failure before
/// the library is forgotten leaves the app where it is, with the error
/// shown; after it, failures are logged and leaving still ends in setup.
pub(crate) async fn handle(app: &TapeApp, state: &AppState) -> AppResult<()> {
    // A failure is then always a change the UI sees, even when the same
    // message is already there from an earlier attempt.
    state.update_status(|status| status.last_error = None);
    // Downloads belong to the device and outlive the session: ask them to
    // stop (their files go when each has stopped). Imports die with the
    // session.
    crate::downloads::cancel_all(state).await?;
    crate::imports::cancel(state)?;
    let info = state.library.info.clone();
    let files = state.library.files.clone();
    let storage = state.library.storage.clone();
    let network = state.network.clone();

    let own = state.library.device_id();
    // Also writes a new discovery secret, which the members get along with
    // the removal; harmless for a device that leaves.
    state
        .library
        .catalog
        .remove_device(own, crate::sync::new_discovery_secret())
        .await
        .map_err(|error| AppError::new(format!("catalog error: {error:?}")))?;
    crate::sync::final_round(state, &state.network, LAST_SYNC).await;
    app.inner
        .config_store
        .forget_library(&info.library_id)
        .await?;
    if let Some(downloads) = &network.downloads {
        let mut progress = downloads.state();
        let stopped = tokio::time::timeout(DOWNLOADS_STOP, progress.wait_for(|d| d.is_idle()));
        if stopped.await.is_err() {
            eprintln!("[tape-app] leaving: downloads still running");
        }
    }
    app.enter_setup();

    // The session is closed when its tasks are aborted. If that did not
    // finish in time, an import may still be writing: sweep another time.
    if !state.shutdown_finished() {
        eprintln!("[tape-app] leaving: the library is still closing; no file is deleted");
        return Ok(());
    }
    let db_path = info.db_path.clone();
    let _ = tokio::task::spawn_blocking(move || {
        crate::managers::config_store::remove_copy(&db_path, None)
    })
    .await;
    crate::file_cleanup::delete_unreferenced(&app.inner.config_store, &files, storage.as_ref())
        .await;
    Ok(())
}
