//! Joining a library shown on another device, with its pairing code.

use std::net::SocketAddr;

use tape_network::lan::DEFAULT_PORT;
use tape_network::pairing_code::PairingCode;

use crate::modes::setup::SetupState;
use crate::{AppError, CreateLibraryInput, Library, StatusViewModel, TapeApp};

pub(crate) async fn handle(app: &TapeApp, state: &SetupState, code: &str) -> Result<(), AppError> {
    let code = PairingCode::parse(code).map_err(|error| AppError::new(error.to_string()))?;
    let address = SocketAddr::from((code.address(), DEFAULT_PORT));
    join_at(app, state, &code, address).await
}

/// Join with the inviter reached at `address` (tests use localhost, which
/// a code cannot carry).
pub(crate) async fn join_at(
    app: &TapeApp,
    state: &SetupState,
    code: &PairingCode,
    address: SocketAddr,
) -> Result<(), AppError> {
    state.publish_status(StatusViewModel::default());
    let network = &app.inner.network;
    let lan = network
        .lan
        .as_ref()
        .ok_or_else(|| AppError::new("syncing is unavailable on this device"))?;
    let device_name = app.config().device_name.clone();
    eprintln!("[tape-app] joining a library from {address}");
    let joined = lan
        .join_at(code, address, &device_name)
        .await
        .map_err(|error| AppError::new(error.to_string()))?;
    network.peers.trust_inviter(joined.inviter, joined.address);

    let db_path = app.inner.config_store.library_db_path(&joined.library.id);
    // A copy kept from a previous membership (this device was removed, or
    // reset) is replaced: what it wrote since was refused by the members,
    // and it wrote under a device id that is over (docs/operations.md,
    // RemoveDevice).
    remove_library_files(&db_path)?;
    let info = app
        .inner
        .config_store
        .create(CreateLibraryInput {
            name: joined.library.name,
            db_path: Some(db_path),
            files_path: Some(app.config().files_path.clone()),
            library_id: Some(joined.library.id),
        })
        .await?;
    // An empty library under the device id the inviter drew: the first
    // sync brings everything, including this membership, written by the
    // inviter.
    let library = Library::create(
        info,
        joined.device,
        device_name,
        app.inner.services.library_storage.clone(),
        app.inner.config_store.files.clone(),
    )
    .await?;
    // The inviter is a member: recorded at once, so that this device keeps
    // trusting it even if the app stops before the first sync.
    library
        .catalog
        .add_device(joined.library.inviter, joined.inviter, joined.inviter_name)
        .await
        .map_err(|error| AppError::new(format!("catalog error: {error:?}")))?;
    if let Err(error) = app.enter_app_async(library).await {
        app.show_error(error.message);
    }
    Ok(())
}

/// Delete a library's database and its journal files, if there are any.
fn remove_library_files(db_path: &std::path::Path) -> Result<(), AppError> {
    let Some(name) = db_path.file_name() else {
        return Ok(());
    };
    for suffix in ["", "-wal", "-shm"] {
        let mut file = name.to_os_string();
        file.push(suffix);
        let path = db_path.with_file_name(file);
        match std::fs::remove_file(&path) {
            Ok(()) => eprintln!("[tape-app] replaced the previous copy {}", path.display()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                return Err(AppError::new(format!(
                    "cannot replace the previous copy of the library {}: {error}",
                    path.display()
                )));
            }
        }
    }
    Ok(())
}
