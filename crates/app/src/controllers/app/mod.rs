pub(crate) mod catalog;
pub(crate) mod devices;
mod leave;
pub(crate) mod playback;
pub(crate) mod search;
pub(crate) mod tags;

use tape_player::Command;

use crate::commands::AppCommand;
use crate::modes::app::AppState;
use crate::{AppError, TapeApp};

pub(crate) async fn handle(
    app: &TapeApp,
    state: AppState,
    command: AppCommand,
) -> Result<(), AppError> {
    match command {
        AppCommand::RefreshNotificationPermission => {
            crate::notifications::refresh_permission(&state);
            Ok(())
        }
        AppCommand::SetNotificationPreferences {
            download_errors,
            now_playing,
        } => crate::notifications::set_preferences(&state, download_errors, now_playing).await,
        AppCommand::RequestNotificationPermission => {
            crate::notifications::request_permission(&state);
            Ok(())
        }
        // These four only say what to show: the views follow, computed by
        // the session's projections, and the next command does not wait.
        AppCommand::SearchPalette(text) => {
            state.projections().search(text);
            Ok(())
        }
        AppCommand::SetLocalOnly(local_only) => {
            state.update_catalog_state(|catalog| catalog.set_local_only(local_only));
            Ok(())
        }
        AppCommand::SetCatalogQuery(query) => {
            state.update_catalog_state(|catalog| catalog.apply_query(query));
            Ok(())
        }
        AppCommand::RefreshLibrary => {
            state.data_changed();
            Ok(())
        }
        AppCommand::ImportPath(path) => crate::imports::import(&state, path),
        AppCommand::CancelImports => {
            crate::imports::cancel(&state);
            Ok(())
        }

        AppCommand::PlayTrack(track_id) => playback::play_track(&state, track_id).await,
        AppCommand::PlayTrackShuffled(track_id) => {
            playback::play_track_shuffled(&state, track_id).await
        }
        AppCommand::PlayNext(track_id) => playback::play_next(&state, track_id).await,
        AppCommand::AddToQueue(track_id) => playback::add_to_queue(&state, track_id).await,
        AppCommand::TogglePlayback => playback::transport(&state, Command::Toggle).await,
        AppCommand::Seek(position) => playback::transport(&state, Command::Seek(position)).await,
        AppCommand::Previous => playback::transport(&state, Command::Previous).await,
        AppCommand::Skip => playback::transport(&state, Command::Next).await,
        AppCommand::RefreshPlayback => playback::refresh(&state).await,

        AppCommand::ActivateTracklistEntry(position) => {
            playback::transport(&state, Command::Jump(position)).await
        }
        AppCommand::SwapTracklistEntries(a, b) => {
            playback::transport(&state, Command::Swap(a, b)).await
        }
        AppCommand::ClearTracklist => playback::transport(&state, Command::Clear).await,
        AppCommand::ActivateQueuedEntry(index) => {
            playback::transport(&state, Command::JumpAdded(index)).await
        }
        AppCommand::SwapQueuedEntries(a, b) => {
            playback::transport(&state, Command::SwapAdded(a, b)).await
        }
        AppCommand::RemoveQueuedEntry(index) => {
            playback::transport(&state, Command::RemoveAdded(index)).await
        }
        AppCommand::ClearQueue => playback::transport(&state, Command::ClearAdded).await,
        AppCommand::RestartCurrentTrack => playback::restart_current(&state).await,

        AppCommand::LoadTrackTags(track_id) => tags::load_track_tags(&state, track_id).await,
        AppCommand::ToggleTrackTag { track_id, tag_id } => {
            tags::toggle_track_tag(&state, track_id, tag_id).await
        }
        AppCommand::CreateTag { name, track_id } => tags::create(&state, name, track_id).await,
        AppCommand::RenameTag { tag_id, name } => tags::rename(&state, tag_id, name).await,
        AppCommand::DeleteTag { tag_id } => tags::delete(&state, tag_id).await,
        AppCommand::AddTracksToTag { tag_id, track_ids } => {
            tags::add_tracks(&state, tag_id, track_ids).await
        }
        AppCommand::SetTagFilter { tag_ids } => {
            tags::set_filter(&state, tag_ids);
            Ok(())
        }

        AppCommand::RefreshDeviceName => devices::refresh_name(&state).await,
        AppCommand::InviteDevice => devices::invite(&state).await,
        AppCommand::CancelInvitation => {
            devices::cancel_invitation(&state);
            Ok(())
        }
        AppCommand::RemoveDevice { device_id } => devices::remove(&state, &device_id).await,
        AppCommand::LeaveLibrary => leave::handle(app, &state).await,

        AppCommand::Download(scope) => crate::downloads::download(&state, scope).await,
        AppCommand::CancelDownloads(scope) => crate::downloads::cancel(&state, &scope).await,
        AppCommand::CancelAllDownloads => {
            crate::downloads::cancel_all(&state).await;
            Ok(())
        }
        AppCommand::ClearDownloadFailures => {
            crate::downloads::clear_failures(&state);
            Ok(())
        }
        AppCommand::DeleteFiles(scope) => crate::file_cleanup::delete_files(&state, scope).await,
    }
}
