use std::path::PathBuf;

use tape_core::{DeviceId, NodeId};
use tape_replication::{DiscoveredPeer, PairingCode, ReplicationManager};

use crate::managers::{DownloadEvent, DownloadJobState, DownloadManager};
use crate::setup::SetupState;
use crate::{AppError, ProgressViewModel, StatusViewModel, TapeApp};

pub(crate) fn submit_code(
    app: &TapeApp,
    state: &SetupState,
    peer_id: String,
    code: String,
) -> Result<(), AppError> {
    let peer = state.discovered_library(&peer_id)?;
    let code = state.validated_pairing_code(code)?;
    eprintln!(
        "[tape-app] setup command submit pairing code peer_id={} code_len={}",
        peer_id,
        code.as_str().len()
    );

    let downloads = DownloadManager::new(
        app.inner.services.file_transfer.clone(),
        app.inner.services.library_storage.clone(),
    );
    let destination = app.inner.config_store.default_library_db_path();
    let state = state.clone();
    let device_id = app.config().device_id.clone();
    let device_name = app.config().device_name.clone();

    app.inner._runtime.spawn(pair_and_download_library(
        state,
        peer,
        code,
        device_id,
        device_name,
        destination,
        downloads,
    ));
    Ok(())
}

async fn pair_and_download_library(
    state: SetupState,
    peer: DiscoveredPeer,
    code: PairingCode,
    device_id: String,
    device_name: String,
    destination: PathBuf,
    downloads: DownloadManager,
) {
    state.publish_replication_task("Validating code...", None);
    eprintln!(
        "[tape-app] setup pairing request starting node={} device={} code_len={}",
        peer.node_id.0,
        peer.device_name,
        code.as_str().len()
    );
    let manager = match ReplicationManager::with_identity(
        NodeId(format!("node:{device_id}")),
        DeviceId(device_id),
        device_name,
    ) {
        Ok(manager) => manager,
        Err(error) => {
            publish_setup_error(&state, format!("replication error: {}", error.message));
            return;
        }
    };

    let paired = match manager.submit_pairing_code(peer, code).await {
        Ok(paired) => {
            eprintln!(
                "[tape-app] setup pairing accepted node={} device={} replication={}",
                paired.node_id.0, paired.device_name, paired.replication_address
            );
            paired
        }
        Err(error) => {
            publish_setup_error(&state, format!("pairing error: {}", error.message));
            return;
        }
    };

    state.publish_replication_task("Downloading library database...", None);
    let download_state = state.clone();
    match downloads
        .download_initial_database_with_events(paired, destination.clone(), move |event| {
            publish_initial_database_download_event(&download_state, event)
        })
        .await
    {
        Ok(path) => {
            eprintln!(
                "[tape-app] setup initial database downloaded path={}",
                path.display()
            );
            state.clear_replication_tasks();
            state.publish_status(StatusViewModel::default());
        }
        Err(error) => publish_setup_error(&state, error.message),
    }
}

fn publish_setup_error(state: &SetupState, message: String) {
    state.publish_replication_error(message.clone());
    state.publish_status(StatusViewModel {
        last_error: Some(message),
        ..StatusViewModel::default()
    });
}

fn publish_initial_database_download_event(state: &SetupState, event: DownloadEvent) {
    match event {
        DownloadEvent::Progress { progress, .. } => {
            state.publish_replication_task("Downloading library database...", Some(progress));
        }
        DownloadEvent::JobChanged(snapshot) => match snapshot.state {
            DownloadJobState::Pending => {
                state.publish_replication_task("Waiting to download library database...", None);
            }
            DownloadJobState::Running => {
                state
                    .publish_replication_task("Downloading library database...", snapshot.progress);
            }
            DownloadJobState::WaitingForConnection => {
                state.publish_replication_task("Waiting for library connection...", None);
            }
            DownloadJobState::Completed(_) => {
                state.publish_replication_task(
                    "Library database downloaded.",
                    snapshot.progress.or(Some(ProgressViewModel {
                        completed: 1,
                        total: 1,
                    })),
                );
            }
            DownloadJobState::Failed(message) => {
                state.publish_replication_error(message);
            }
            DownloadJobState::Cancelled => {
                state.publish_replication_error("Library database download was cancelled");
            }
        },
    }
}
