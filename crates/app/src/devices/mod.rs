//! The members of the library: inviting a device, removing one.

pub(crate) mod create_library;
pub(crate) mod device_name;
pub(crate) mod join_library;
pub(crate) mod leave;
pub(crate) mod replication;
pub(crate) mod sync;

use tape_core::ops::{DeviceId, DevicePlatform};
use tape_network::pairing::{INVITATION_LIFETIME, InvitedLibrary, private_addresses};

use crate::devices::sync::refresh_members;
use crate::state::app::AppState;
use crate::{AppError, AppResult, DeviceCommand};

pub(crate) async fn handle(state: &AppState, command: DeviceCommand) -> AppResult<()> {
    match command {
        DeviceCommand::RefreshDeviceName => refresh_name(state).await,
        DeviceCommand::SyncNow => {
            state.update_status(|status| status.last_error = None);
            sync_now(state)
        }
        DeviceCommand::InviteDevice => {
            // A failure is then always a change the UI sees, even when the
            // same message is already there from an earlier attempt.
            state.update_status(|status| status.last_error = None);
            invite(state).await
        }
        DeviceCommand::CancelInvitation => {
            cancel_invitation(state);
            Ok(())
        }
        DeviceCommand::RemoveDevice { device_id } => {
            state.update_status(|status| status.last_error = None);
            remove(state, &device_id).await
        }
    }
}

fn sync_now(state: &AppState) -> AppResult<()> {
    let Some(network) = &state.device.network else {
        return Err(AppError::Unavailable(
            "syncing is unavailable on this device",
        ));
    };
    network.peers.manual_sync_wanted.notify_one();
    Ok(())
}

/// Publish the system name and platform when this device's description changes.
pub(crate) async fn refresh_name(state: &AppState) -> AppResult<()> {
    let _refresh = state.device.name_refresh.lock().await;
    let name = state.device.name.current();
    state.device.store.device_name(&name).await?;
    let device = state.library.device_id();
    let devices = state.library.catalog.devices().await?;
    if let Some(platform) = DevicePlatform::current()
        && devices.iter().any(|member| {
            member.id == device && (member.name != name || member.platform != Some(platform))
        })
    {
        state
            .library
            .catalog
            .describe_device(device, name, platform)
            .await?;
    }
    refresh_members(state).await;
    Ok(())
}

/// Open an invitation and show its code. When a device joins with it, it
/// becomes a member under a device id drawn now (`AddDevice`) and is
/// accepted. A device that was a member before (removed, or reset) comes
/// back under the new id.
pub(crate) async fn invite(state: &AppState) -> AppResult<()> {
    let Some(network) = &state.device.network else {
        return Err(AppError::Unavailable(
            "syncing is unavailable on this device",
        ));
    };
    let lan = network.lan.clone();
    let address = *private_addresses().first().ok_or(AppError::Unavailable(
        "Connect this device to Wi-Fi or a local network to add another device.",
    ))?;
    let library = InvitedLibrary {
        id: state.library.info.library_id.0.clone(),
        name: state.library.info.name.clone(),
        inviter: state.library.device_id(),
        secret: state
            .library
            .catalog
            .discovery_secret()
            .await?
            .ok_or(AppError::Unavailable("library has no discovery secret"))?,
    };
    let mut invitation = lan.invite(library, &state.device.name.current(), address)?;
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
                refresh_members(&task_state).await;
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
    if let Some(network) = &state.device.network {
        network.lan.cancel_invitation();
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
    state.library.catalog.remove_device(device).await?;
    refresh_members(state).await;
    let forgotten = state.sync_forgotten.lock().await;
    if !*forgotten {
        let active = state.active_peer_ids();
        let mut saved = state
            .device
            .store
            .peer_last_synced(&state.library.info.library_id)
            .await;
        let before = saved.len();
        saved.retain(|peer, _| active.contains(&peer.0));
        if saved.len() != before
            && let Err(error) = state
                .device
                .store
                .set_peer_last_synced(&state.library.info.library_id, &saved)
                .await
        {
            log::warn!("cannot prune removed device sync time: {error}");
        }
    }
    Ok(())
}
