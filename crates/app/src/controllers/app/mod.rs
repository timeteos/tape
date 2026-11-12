pub(crate) mod catalog;
pub(crate) mod devices;
mod leave;
pub(crate) mod playback;
pub(crate) mod search;
pub(crate) mod tags;
mod tracklist;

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
            crate::notifications::refresh_permission(&state)
        }
        AppCommand::SetNotificationPreferences {
            download_errors,
            now_playing,
        } => crate::notifications::set_preferences(&state, download_errors, now_playing).await,
        AppCommand::RequestNotificationPermission => {
            crate::notifications::request_permission(&state)
        }
        // These four only say what to show: the views follow, computed by
        // the session's projections, and the next command does not wait.
        AppCommand::SearchPalette(text) => Ok(state.projections().search(text)),
        AppCommand::SetLocalOnly(local_only) => Ok(search::set_local_only(&state, local_only)),
        AppCommand::SetCatalogQuery(query) => Ok(catalog::set_query(&state, query)),
        AppCommand::RefreshLibrary => Ok(state.data_changed()),
        AppCommand::ImportPath(path) => crate::imports::import(&state, path),
        AppCommand::CancelImports => crate::imports::cancel(&state),

        AppCommand::PlayTrack(track_id) => playback::play_track(&state, track_id).await,
        AppCommand::PlayTrackShuffled(track_id) => {
            playback::play_track_shuffled(&state, track_id).await
        }
        AppCommand::PlayNext(track_id) => playback::play_next(&state, track_id).await,
        AppCommand::AddToQueue(track_id) => playback::add_to_queue(&state, track_id).await,
        AppCommand::TogglePlayback => playback::toggle(&state).await,
        AppCommand::Seek(position) => playback::seek(&state, position).await,
        AppCommand::Previous => playback::previous(&state).await,
        AppCommand::Skip => playback::skip(&state).await,
        AppCommand::RefreshPlayback => playback::refresh(&state).await,

        AppCommand::ActivateTracklistEntry(position) => tracklist::activate(&state, position).await,
        AppCommand::SwapTracklistEntries(a, b) => tracklist::swap(&state, a, b).await,
        AppCommand::ClearTracklist => tracklist::clear(&state).await,
        AppCommand::ActivateQueuedEntry(index) => tracklist::activate_queued(&state, index).await,
        AppCommand::SwapQueuedEntries(a, b) => tracklist::swap_queued(&state, a, b).await,
        AppCommand::RemoveQueuedEntry(index) => tracklist::remove_queued(&state, index).await,
        AppCommand::ClearQueue => tracklist::clear_queue(&state).await,
        AppCommand::RestartCurrentTrack => tracklist::restart_current(&state).await,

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
        AppCommand::SetTagFilter { tag_ids } => Ok(tags::set_filter(&state, tag_ids)),

        AppCommand::RefreshDeviceName => devices::refresh_name(&state).await,
        AppCommand::InviteDevice => devices::invite(&state).await,
        AppCommand::CancelInvitation => devices::cancel_invitation(&state),
        AppCommand::RemoveDevice { device_id } => devices::remove(&state, &device_id).await,
        AppCommand::LeaveLibrary => leave::handle(app, &state).await,

        AppCommand::Download(scope) => crate::downloads::download(&state, scope).await,
        AppCommand::CancelDownloads(scope) => crate::downloads::cancel(&state, &scope).await,
        AppCommand::CancelAllDownloads => crate::downloads::cancel_all(&state).await,
        AppCommand::ClearDownloadFailures => crate::downloads::clear_failures(&state),
        AppCommand::DeleteFiles(scope) => crate::file_cleanup::delete_files(&state, scope).await,
    }
}
