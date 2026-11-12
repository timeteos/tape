//! The members of the library: inviting a device, removing one.

pub(crate) mod create_library;
pub(crate) mod device_name;
pub(crate) mod join_library;
pub(crate) mod leave;
pub(crate) mod replication;
pub(crate) mod sync;

use tape_core::ops::DeviceId;
use tape_network::pairing::{INVITATION_LIFETIME, InvitedLibrary, private_addresses};

use crate::devices::sync::refresh_members;
use crate::state::app::AppState;
use crate::{AppError, AppResult};

/// Only this device publishes its system name; repeat reads do not append
/// redundant operations. RenameDevice already travels with normal replication.
pub(crate) async fn refresh_name(state: &AppState) -> AppResult<()> {
    let name = state.network.device_name.current();
    state.network.config_store.device_name(&name).await?;
    let device = state.library.device_id();
    let devices = state.library.catalog.devices().await?;
    if devices
        .iter()
        .any(|member| member.id == device && member.name != name)
    {
        state.library.catalog.rename_device(device, name).await?;
    }
    refresh_members(state, &state.library, &state.network).await;
    Ok(())
}

/// Open an invitation and show its code. When a device joins with it, it
/// becomes a member under a device id drawn now (`AddDevice`) and is
/// accepted. A device that was a member before (removed, or reset) comes
/// back under the new id.
pub(crate) async fn invite(state: &AppState) -> AppResult<()> {
    let network = state.network.clone();
    let lan = network
        .lan
        .clone()
        .ok_or_else(|| AppError::Unavailable("syncing is unavailable on this device"))?;
    let address = *private_addresses()
        .first()
        .ok_or_else(|| AppError::Unavailable("this device is not on a local network"))?;
    let library = InvitedLibrary {
        id: state.library.info.library_id.clone(),
        name: state.library.info.name.clone(),
        inviter: state.library.device_id(),
    };
    let mut invitation = lan.invite(library, &network.device_name.current(), address)?;
    state.publish_invitation(Some(invitation.code.to_display()), None);

    let task_state = state.clone();
    let runtime = tokio::runtime::Handle::current();
    state.spawn_session_task(&runtime, async move {
        // Closed if the session ends first (another library opened).
        let _close = CloseInvitation {
            lan: lan.clone(),
            id: invitation.id,
        };
        let request = tokio::select! {
            request = invitation.requests.recv() => request,
            _ = tokio::time::sleep(INVITATION_LIFETIME) => None,
        };
        let Some(request) = request else {
            // Expired, or replaced by a newer invitation (which shows its
            // own code).
            if lan.close_invitation(invitation.id) {
                task_state.publish_invitation(None, None);
            }
            return;
        };
        let name = request.name.clone();
        let device = crate::devices::sync::new_device_id();
        match task_state
            .library
            .catalog
            .add_device(device, request.key, &name)
            .await
        {
            Ok(()) => {
                refresh_members(&task_state, &task_state.library, &network).await;
                request.accept(device);
                task_state.publish_invitation(None, Some(format!("{name} joined the library")));
            }
            Err(error) => {
                request.decline();
                let reason = format!("{name} could not join: {error:?}");
                task_state.publish_invitation(None, Some(reason));
            }
        }
    });
    Ok(())
}

struct CloseInvitation {
    lan: std::sync::Arc<tape_network::lan::LanNetwork>,
    id: u64,
}

impl Drop for CloseInvitation {
    fn drop(&mut self) {
        self.lan.close_invitation(self.id);
    }
}

pub(crate) fn cancel_invitation(state: &AppState) {
    if let Some(lan) = &state.network.lan {
        lan.cancel_invitation();
    }
    state.publish_invitation(None, None);
}

pub(crate) async fn remove(state: &AppState, device_id: &str) -> AppResult<()> {
    let device = u64::from_str_radix(device_id, 16)
        .map(DeviceId)
        .map_err(|_| AppError::Invalid(format!("not a device id: {device_id}")))?;
    if device == state.library.device_id() {
        return Err(AppError::Invalid(
            "this device cannot remove itself".to_owned(),
        ));
    }
    state
        .library
        .catalog
        .remove_device(device, crate::devices::sync::new_discovery_secret())
        .await?;
    refresh_members(state, &state.library, &state.network).await;
    Ok(())
}
