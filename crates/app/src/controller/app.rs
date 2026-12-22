use crate::catalog::tags;
use crate::commands::AppCommand;
use crate::devices::{self, leave};
use crate::state::app::AppState;
use crate::{AppError, DeviceSettingsChange, TapeApp};

/// Route a command to its owner. Playback and file commands only join their
/// owner's queue: a worker of the session runs them, so a slow one does not
/// hold the controller. The others are quick, or only queue, and run here.
pub(crate) async fn handle(
    app: &TapeApp,
    state: AppState,
    command: AppCommand,
) -> Result<(), AppError> {
    match command {
        AppCommand::SelectPlayer(id) => crate::remote::select(&state, id),
        AppCommand::PlayerPicker(open) => {
            state.remote.picker.send_replace(open);
            Ok(())
        }
        AppCommand::SetRemoteVolume {
            device,
            session,
            output,
            percent,
        } => crate::remote::set_volume(&state, device, session, output, percent),
        AppCommand::QuickPlayback { device, play } => crate::remote::quick(&state, device, play),
        AppCommand::Playback(command) if state.remote.selected() => {
            crate::remote::send(&state, command)
        }
        AppCommand::Playback(command) | AppCommand::LocalPlayback(command) => {
            let request = state.read_catalog_state(|catalog| {
                crate::playback::PlaybackRequest::capture(catalog, command)
            });
            if let Some(request) = request {
                state.queue_playback(request);
            }
            Ok(())
        }
        AppCommand::Files(command) => {
            state.queue_files(command);
            Ok(())
        }
        AppCommand::Catalog(command) => crate::catalog::handle(&state, command).await,
        AppCommand::Share(command) => crate::files::sharing::handle(app, &state, command),
        AppCommand::Imports(command) => crate::files::imports::handle(&state, command),
        AppCommand::Tags(command) => tags::handle(app, &state, command).await,
        AppCommand::SetArtistImage {
            artist,
            slot,
            image,
        } => app.set_artist_image(artist, slot, image).await,
        AppCommand::Devices(command) => devices::handle(&state, command).await,
        AppCommand::Notifications(command) => crate::notifications::handle(&state, command),
        AppCommand::UpdateDeviceSettings(change) => {
            let _preferences = if matches!(change, DeviceSettingsChange::SetAutoDownloadMargin(_)) {
                Some(state.auto_download.preferences.lock().await)
            } else {
                None
            };
            let (previous, next) = state
                .device
                .update_settings(|settings| settings.apply(change))
                .await?;
            state
                .notifications
                .clear_disabled(previous.notifications, next.notifications);
            if previous.auto_download_margin_bytes != next.auto_download_margin_bytes {
                state.auto_download_wanted();
            }
            if previous.volume_normalization != next.volume_normalization {
                state.playback.refresh_items().await;
            }
            // The duel shown may not be on this device: a new one is drawn.
            if previous.duel_local_only != next.duel_local_only
                && state.ranking.read(|view| view.loaded)
            {
                crate::ranking::show(&state).await?;
            }
            Ok(())
        }
        AppCommand::LeaveLibrary => {
            let result = leave::handle(app, &state).await;
            if result.is_err() {
                crate::files::auto_download::start(&state, &tokio::runtime::Handle::current());
            }
            result
        }
    }
}
