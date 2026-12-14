//! Joining a library shown on another device, with its pairing code.
//!
//! Pairing records the library and the inviter, then a task of the app's
//! runtime makes the first sync with the inviter, still in onboarding: the
//! library opens only once that sync is done and the user has finished the
//! onboarding screens ([`OnboardingCommand::Finish`]), so it is never shown
//! empty. The library becomes the active one when that sync is done: an app
//! that stops before restarts in onboarding.
//!
//! [`OnboardingCommand::Finish`]: crate::OnboardingCommand::Finish

use std::net::SocketAddr;

use tape_network::PeerId;
use tape_network::identity::peer_id_of;
use tape_network::pairing_code::PairingCode;

use crate::state::onboarding::OnboardingState;
use crate::{
    AppError, CreateLibraryInput, JoiningViewModel, Library, Session, StatusViewModel, TapeApp,
};

pub(crate) async fn handle(
    app: &TapeApp,
    state: &OnboardingState,
    code: &str,
) -> Result<(), AppError> {
    join(app, state, async {
        let code = PairingCode::parse(code)?;
        let address = SocketAddr::from((code.address(), code.port()));
        pair(app, state, &code, address).await
    })
    .await
}

/// Join with the inviter reached at `address` (tests use localhost, which
/// a code cannot carry). Returns once paired: the first sync goes on in a
/// task.
#[cfg(test)]
pub(crate) async fn join_at(
    app: &TapeApp,
    state: &OnboardingState,
    code: &PairingCode,
    address: SocketAddr,
) -> Result<(), AppError> {
    join(app, state, pair(app, state, code, address)).await
}

async fn join(
    app: &TapeApp,
    state: &OnboardingState,
    pair: impl Future<Output = Result<(Library, PeerId), AppError>>,
) -> Result<(), AppError> {
    let session = app.session();
    state.publish_status(StatusViewModel::default());
    state.publish_joining(JoiningViewModel::Pairing);
    let paired = tokio::select! {
        biased;
        () = state.wait_closed() => return Ok(()),
        result = pair => result,
    };
    match paired {
        Ok((library, inviter)) => {
            state.publish_joining(JoiningViewModel::Syncing {
                received: 0,
                to_receive: 0,
            });
            spawn_first_sync(app, session, state.clone(), library, inviter);
            Ok(())
        }
        Err(error) => {
            state.publish_joining(JoiningViewModel::Idle);
            Err(error)
        }
    }
}

/// Pair, and record the library with the inviter as its member. The
/// inviter's peer id is returned with it.
async fn pair(
    app: &TapeApp,
    state: &OnboardingState,
    code: &PairingCode,
    address: SocketAddr,
) -> Result<(Library, PeerId), AppError> {
    let device = &state.device;
    let Some(network) = &device.network else {
        return Err(AppError::Unavailable(
            "syncing is unavailable on this device",
        ));
    };
    let device_name = device.name.current();
    log::debug!("joining a library from {address}");
    let joined = network.lan.join_at(code, address, &device_name).await?;
    let inviter = peer_id_of(&joined.inviter);
    tape_network::lan::Peers::remember_address(&*network.peers, &inviter, joined.address);

    // A new folder for this membership: a copy kept from a previous one
    // (this device was removed, or reset) stays the library's record until
    // the new one is ready, then goes (ADR 0001, RemoveDevice).
    let library_id = tape_core::LibraryId(joined.library.id);
    let db_path = device.store.library_db_path(&library_id, joined.device)?;
    let info = device
        .store
        .create(CreateLibraryInput {
            name: joined.library.name,
            db_path,
            library_id,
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
    Ok((library, inviter))
}

/// The first sync, then the library's opening once the user is done with
/// the screens. Not part of the command that paired: the onboarding
/// commands (a theme change) must go on meanwhile. It ends with the
/// onboarding session, and holds the app only to open the library.
fn spawn_first_sync(
    app: &TapeApp,
    session: Session,
    state: OnboardingState,
    library: Library,
    inviter: PeerId,
) {
    let runtime = app.inner.runtime.clone();
    let app = std::sync::Arc::downgrade(&app.inner);
    runtime.spawn(async move {
        let open = async {
            // Pairing succeeded through this network.
            let device = &state.device;
            let Some(network) = &device.network else {
                return;
            };
            let progress = |received, to_receive| {
                state.publish_joining(JoiningViewModel::Syncing {
                    received,
                    to_receive,
                });
            };
            let failed = |error| state.publish_last_error(error);
            let synced =
                crate::devices::sync::first_sync(&library, network, &inviter, progress, failed)
                    .await;
            if let Ok(synced_at_ms) = synced {
                if let Some(at_ms) = synced_at_ms
                    && let Err(error) = device
                        .store
                        .record_peer_synced(&library.info.library_id, &inviter, at_ms)
                        .await
                {
                    log::warn!("cannot remember first sync time: {error}");
                }
                state.publish_status(StatusViewModel::default());
                state.publish_joining(JoiningViewModel::Synced);
                state.wait_finished().await;
            }
            let Some(inner) = app.upgrade() else {
                return;
            };
            let app = TapeApp { inner };
            let opened = async {
                synced?;
                state.publish_joining(JoiningViewModel::Opening);
                device.store.set_active_library(library.info.id).await?;
                app.enter_app_for_session(session, device.clone(), library)
                    .await
            };
            if let Err(error) = opened.await {
                app.show_session_error(session, error);
            }
        };
        tokio::select! {
            biased;
            () = state.wait_closed() => {}
            () = open => {}
        }
    });
}
