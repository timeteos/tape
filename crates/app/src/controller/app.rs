use crate::catalog::tags;
use crate::commands::AppCommand;
use crate::devices::{self, leave};
use crate::state::app::AppState;
use crate::{AppError, CatalogCommand, DeviceSettingsChange, TapeApp};

/// Route a command to its owner. Playback and file commands only join their
/// owner's queue: a worker of the session runs them, so a slow one does not
/// hold the controller. The others are quick, or only queue, and run here.
pub(crate) async fn handle(
    app: &TapeApp,
    state: AppState,
    command: AppCommand,
) -> Result<(), AppError> {
    match command {
        AppCommand::Playback(command) => {
            let request = state
                .catalog_state
                .read(|catalog| crate::playback::PlaybackRequest::capture(catalog, command));
            state.queue_playback(request);
            Ok(())
        }
        AppCommand::Files(command) => {
            state.queue_files(command);
            Ok(())
        }
        AppCommand::ShowHome => {
            crate::home::show(&state);
            Ok(())
        }
        AppCommand::Catalog(command) => {
            // Choosing a listing leaves the home page; a page, a range or a
            // sort does not.
            if matches!(
                command,
                CatalogCommand::ShowTracks
                    | CatalogCommand::ShowAlbums
                    | CatalogCommand::ShowArtists
                    | CatalogCommand::SetTagFilter { .. }
            ) {
                crate::home::hide(&state);
            }
            crate::catalog::handle(&state, command).await
        }
        AppCommand::Imports(command) => crate::files::imports::handle(&state, command),
        AppCommand::Tags(command) => tags::handle(app, &state, command).await,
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
