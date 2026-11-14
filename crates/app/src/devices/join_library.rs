//! Joining a library shown on another device, with its pairing code.

use std::net::SocketAddr;

use tape_network::pairing_code::PairingCode;

use crate::state::setup::SetupState;
use crate::{AppError, CreateLibraryInput, Library, StatusViewModel, TapeApp};

pub(crate) async fn handle(app: &TapeApp, state: &SetupState, code: &str) -> Result<(), AppError> {
    let code = PairingCode::parse(code)?;
    let address = SocketAddr::from((code.address(), code.port()));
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
    let device = &state.device;
    let Some(network) = &device.network else {
        return Err(AppError::Unavailable(
            "syncing is unavailable on this device",
        ));
    };
    let device_name = device.name.current();
    log::debug!("joining a library from {address}");
    let joined = network.lan.join_at(code, address, &device_name).await?;
    tape_network::lan::Peers::remember_address(
        &*network.peers,
        &tape_network::identity::peer_id_of(&joined.inviter),
        joined.address,
    );

    // A new folder for this membership: a copy kept from a previous one
    // (this device was removed, or reset) stays the library's record until
    // the new one is ready, then goes (ADR 0001, RemoveDevice).
    let db_path = device
        .store
        .library_db_path(&joined.library.id, joined.device)?;
    let info = device
        .store
        .create(CreateLibraryInput {
            name: joined.library.name,
            db_path,
            library_id: joined.library.id,
        })
        .await?;
    // A library under the device id the inviter drew, with only this
    // membership: the first sync brings everything else.
    let library = Library::create(
        info,
        joined.device,
        device.identity.key(),
        device_name,
        joined.library.secret,
        app.inner.services.library_storage.clone(),
        device.store.files.clone(),
    )
    .await?;

    // The inviter is a member: recorded at once, so that this device keeps
    // trusting it even if the app stops before the first sync.
    library
        .catalog
        .add_device(joined.library.inviter, joined.inviter, joined.inviter_name)
        .await?;
    device
        .store
        .forget_other_copies(&library.info.library_id, library.info.id)
        .await?;
    // The covers are requested after the first sync (ADR 0005); kept, so
    // that quitting before it does not lose the request.
    if let Err(error) = device
        .store
        .set_covers_wanted(&library.info.library_id, true)
        .await
    {
        log::warn!("covers will not be downloaded: {error}");
    }
    if let Err(error) = app.enter_app_async(device.clone(), library).await {
        app.show_error(error.to_string());
    }
    Ok(())
}
