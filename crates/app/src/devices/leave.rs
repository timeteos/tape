//! This device leaves the library (ADR 0001, `RemoveDevice`; ADR 0003,
//! "Removing a library from a device").

use std::time::Duration;

use crate::state::app::AppState;
use crate::{AppResult, TapeApp};

/// How long the last sync may take, so that leaving never hangs on a member
/// that is away.
const LAST_SYNC: Duration = Duration::from_secs(5);
/// How long to wait for cancelled downloads to stop.
const DOWNLOADS_STOP: Duration = Duration::from_secs(2);

/// In order: stop what writes files; write the removal of this device;
/// give it, and what is still pending, to the members that can be reached;
/// forget the library on this device; go to onboarding; delete the library's
/// database; delete the files no library on the device uses.
///
/// Runs in the controller, which handles one command at a time: no library
/// is created or joined, and no file written for one, while it sweeps.
/// Going to onboarding waits for the library to close (ADR 0010). A failure before
/// the library is forgotten leaves the app where it is, with the error
/// shown; after it, failures are logged and leaving still ends in onboarding.
pub(crate) async fn handle(app: &TapeApp, state: &AppState) -> AppResult<()> {
    // A failure is then always a change the UI sees, even when the same
    // message is already there from an earlier attempt.
    state.update_status(|status| status.last_error = None);
    // Downloads belong to the device and outlive the session: ask them to
    // stop (their files go when each has stopped). Imports die with the
    // session.
    state.auto_download.stop().await;
    crate::files::downloads::cancel_all(state).await;
    crate::files::imports::cancel(state);
    let info = state.library.info.clone();
    let files = state.library.files.clone();
    let storage = state.library.storage.clone();
    let device = state.device.clone();

    let own = state.library.device_id();
    // A removal learned through replication already ended this membership.
    if state
        .library
        .catalog
        .devices()
        .await?
        .iter()
        .any(|member| member.id == own)
    {
        state.library.catalog.remove_device(own).await?;
        crate::devices::sync::final_round(state, LAST_SYNC).await;
    }
    {
        let mut forgotten = state.auto_download.preferences.lock().await;
        let mut sync_forgotten = state.sync_forgotten.lock().await;
        device
            .update_settings(|settings| settings.forget_library(&info.library_id))
            .await?;
        device.store.forget_library(&info.library_id).await?;
        *sync_forgotten = true;
        *forgotten = true;
    }
    if let Some(network) = &device.network {
        let mut progress = network.downloads.state();
        let stopped =
            tokio::time::timeout(DOWNLOADS_STOP, progress.wait_for(|d| d.is_queue_empty()));
        if stopped.await.is_err() {
            log::warn!("leaving: downloads still running");
        }
    }
    app.enter_onboarding(device.clone());

    // The session is closed when its tasks are aborted. If that did not
    // finish in time, an import may still be writing: sweep another time.
    if !state.shutdown_finished() {
        log::warn!("leaving: the library is still closing; no file is deleted");
        return Ok(());
    }
    let db_path = info.db_path.clone();
    let _ = tokio::task::spawn_blocking(move || {
        crate::store::config_store::remove_copy(&db_path, None)
    })
    .await;
    crate::files::cleanup::delete_unreferenced(&device.store, &files, storage.as_ref()).await;
    Ok(())
}
