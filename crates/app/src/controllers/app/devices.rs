//! The members of the library: inviting a device, removing one.

use tape_core::ops::DeviceId;
use tape_network::pairing::{INVITATION_LIFETIME, InvitedLibrary, private_addresses};

use crate::modes::app::AppState;
use crate::sync::refresh_members;
use crate::{AppError, AppResult};

/// Open an invitation and show its code. When a device joins with it, it
/// becomes a member (`AddDevice`) and is accepted.
pub(crate) async fn invite(state: &AppState) -> AppResult<()> {
    let network = state.network.clone();
    let lan = network
        .lan
        .clone()
        .ok_or_else(|| AppError::new("syncing is unavailable on this device"))?;
    let address = *private_addresses()
        .first()
        .ok_or_else(|| AppError::new("this device is not on a local network"))?;
    let library = InvitedLibrary {
        id: state.library.info.library_id.clone(),
        name: state.library.info.name.clone(),
    };
    let mut invitation = lan
        .invite(library, &network.device_name, address)
        .map_err(|error| AppError::new(error.to_string()))?;
    state.publish_invitation(Some(invitation.code.to_display()), None);

    let state = state.clone();
    let runtime = tokio::runtime::Handle::current();
    state.clone().spawn_session_task(&runtime, async move {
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
                state.publish_invitation(None, None);
            }
            return;
        };
        let name = request.name.clone();
        let added = state.library.catalog.add_device(request.key, &name).await;
        let member = match &added {
            Ok(_) => state
                .library
                .catalog
                .devices()
                .await
                .is_ok_and(|devices| devices.iter().any(|device| device.key == request.key)),
            Err(_) => false,
        };
        if member {
            refresh_members(&state, &state.library, &network).await;
            request.accept();
            state.publish_invitation(None, Some(format!("{name} joined the library")));
        } else {
            request.decline();
            let reason = match added {
                Err(error) => format!("{name} could not join: {error:?}"),
                // AddDevice is ignored for a removed key.
                Ok(_) => format!(
                    "{name} was removed from this library before; reset its data to add it again"
                ),
            };
            state.publish_invitation(None, Some(reason));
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

pub(crate) fn cancel_invitation(state: &AppState) -> AppResult<()> {
    if let Some(lan) = &state.network.lan {
        lan.cancel_invitation();
    }
    state.publish_invitation(None, None);
    Ok(())
}

pub(crate) async fn remove(state: &AppState, device_id: &str) -> AppResult<()> {
    let device = u64::from_str_radix(device_id, 16)
        .map(DeviceId)
        .map_err(|_| AppError::new(format!("not a device id: {device_id}")))?;
    if device == state.network.identity.device_id() {
        return Err(AppError::new("this device cannot remove itself"));
    }
    state
        .library
        .catalog
        .remove_device(device, crate::sync::new_discovery_secret())
        .await
        .map_err(|error| AppError::new(format!("catalog error: {error:?}")))?;
    refresh_members(state, &state.library, &state.network).await;
    Ok(())
}
