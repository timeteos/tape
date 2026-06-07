use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use tape_catalog::KnownPeer;
use tape_core::{DeviceId, NodeId};
use tape_replication::{AdvertisedLibrary, DiscoveredPeer, PairingCode, ReplicationManager};

use crate::managers::{DownloadEvent, DownloadJobState, DownloadManager};
use crate::modes::setup::SetupState;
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
    state.stop_library_discovery_subscription()?;

    let downloads = DownloadManager::new(
        app.inner.config_store.clone(),
        app.inner.services.file_transfer.clone(),
        app.inner.services.library_storage.clone(),
    );
    let state = state.clone();
    let device_id = app.config().device_id.clone();
    let device_name = app.config().device_name.clone();

    app.inner._runtime.spawn(pair_and_download_library(
        app.clone(),
        state,
        peer,
        code,
        device_id,
        device_name,
        downloads,
    ));
    Ok(())
}

async fn pair_and_download_library(
    app: TapeApp,
    state: SetupState,
    peer: DiscoveredPeer,
    code: PairingCode,
    device_id: String,
    device_name: String,
    downloads: DownloadManager,
) {
    let advertised_library = peer.library.clone();
    state.publish_replication_task("Validating code...", None);
    eprintln!(
        "[tape-app] setup pairing request starting node={} device={} code_len={}",
        peer.node_id.0,
        peer.device_name,
        code.as_str().len()
    );
    let manager = match ReplicationManager::with_identity(
        NodeId(format!("node:{device_id}")),
        DeviceId(device_id.clone()),
        device_name.clone(),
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
    let paired_library = paired.library.clone().or(advertised_library);

    state.publish_replication_task("Downloading library database...", None);
    let download_state = state.clone();
    match downloads
        .download_initial_database_with_events(paired.clone(), move |event| {
            publish_initial_database_download_event(&download_state, event)
        })
        .await
    {
        Ok(path) => {
            eprintln!(
                "[tape-app] setup initial database downloaded path={}",
                path.display()
            );
            state.publish_replication_task("Preparing library database...", None);
            if let Err(error) = reset_download_state(&path).await {
                publish_setup_error(&state, error.message);
                return;
            }

            state.publish_replication_task("Opening library...", None);
            let library_name = library_name(paired_library_name(&paired_library));
            let library_info = match app
                .inner
                .config_store
                .add_existing_library(library_name, path)
                .await
            {
                Ok(library_info) => library_info,
                Err(error) => {
                    publish_setup_error(&state, error.message);
                    return;
                }
            };
            let library = match app
                .inner
                .config_store
                .load_db(
                    library_info,
                    device_id,
                    device_name,
                    app.inner.services.library_storage.clone(),
                )
                .await
            {
                Ok(library) => library,
                Err(error) => {
                    publish_setup_error(&state, error.message);
                    return;
                }
            };
            if let Err(error) = remember_peer(&library, &paired).await {
                publish_setup_error(&state, error.message);
                return;
            }
            state.publish_replication_task("Downloading artwork...", None);
            let artwork_state = state.clone();
            if let Err(error) = downloads
                .download_missing_artworks_with_events(&library, paired, move |event| {
                    publish_missing_artwork_download_event(&artwork_state, event)
                })
                .await
            {
                publish_setup_error(&state, error.message);
                return;
            }
            state.publish_status(StatusViewModel::default());
            if let Err(error) = app.enter_app_async(library).await {
                publish_setup_error(&state, error.message);
            }
        }
        Err(error) => publish_setup_error(&state, error.message),
    }
}

async fn remember_peer(
    library: &crate::Library,
    peer: &tape_replication::PairedPeer,
) -> Result<(), AppError> {
    library
        .catalog
        .upsert_known_peer(&KnownPeer {
            node_id: peer.node_id.clone(),
            device_id: peer.device_id.clone(),
            last_device_name: peer.device_name.clone(),
            last_replication_address: Some(peer.replication_address.to_string()),
            last_pairing_address: Some(peer.pairing_address.to_string()),
            last_seen_at_ms: Some(unix_time_ms()),
            last_reachable_at_ms: None,
            last_error: None,
        })
        .await
        .map_err(|error| AppError::new(format!("failed to remember paired peer: {error}")))
}

fn unix_time_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or_default()
}

async fn reset_download_state(path: &Path) -> Result<(), AppError> {
    eprintln!(
        "[tape-app] setup resetting downloaded library local state db={}",
        path.display()
    );
    let database = libsql::Builder::new_local(path.to_path_buf())
        .build()
        .await?;
    let connection = database.connect()?;
    let reset_blobs = connection
        .execute(
            r#"
            UPDATE blob_cache
            SET status = 'missing', local_path = NULL
            "#,
            (),
        )
        .await?;
    let reset_peers = connection.execute("DELETE FROM known_peers", ()).await?;
    let reset_replication = connection
        .execute("DELETE FROM replication_state", ())
        .await?;
    eprintln!(
        "[tape-app] setup downloaded library local state reset blobs={} known_peers={} replication_states={}",
        reset_blobs, reset_peers, reset_replication
    );
    Ok(())
}

fn paired_library_name(library: &Option<AdvertisedLibrary>) -> Option<String> {
    library.as_ref().map(|library| library.name.clone())
}

fn library_name(name: Option<String>) -> String {
    name.filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| "Tape Library".to_owned())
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
            DownloadJobState::Completed => {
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

fn publish_missing_artwork_download_event(state: &SetupState, event: DownloadEvent) {
    match event {
        DownloadEvent::Progress { progress, .. } => {
            state.publish_replication_task("Downloading artwork...", Some(progress));
        }
        DownloadEvent::JobChanged(snapshot) => match snapshot.state {
            DownloadJobState::Pending => {
                state.publish_replication_task("Waiting to download artwork...", None);
            }
            DownloadJobState::Running => {
                state.publish_replication_task("Downloading artwork...", snapshot.progress);
            }
            DownloadJobState::WaitingForConnection => {
                state.publish_replication_task("Waiting for artwork connection...", None);
            }
            DownloadJobState::Completed => {
                state.publish_replication_task(
                    format!("Downloaded {} artwork files.", snapshot.downloaded_items),
                    snapshot.progress.or(Some(ProgressViewModel {
                        completed: snapshot.completed_items,
                        total: snapshot.total_items,
                    })),
                );
            }
            DownloadJobState::Failed(message) => {
                state.publish_replication_error(message);
            }
            DownloadJobState::Cancelled => {
                state.publish_replication_error("Artwork download was cancelled");
            }
        },
    }
}
