pub(crate) mod catalog;
pub(crate) mod import;
mod playback;
mod replication;
mod search;
pub(crate) mod tags;
mod tracklist;

use crate::AppError;
use crate::commands::AppCommand;
use crate::modes::app::AppState;
use crate::tape::TapeApp;

pub(crate) async fn handle(
    app: &TapeApp,
    state: AppState,
    command: AppCommand,
) -> Result<(), AppError> {
    match command {
        AppCommand::SetSearchQuery(query) => search::set_query(&state, query).await,
        AppCommand::SetCatalogQuery(query) => catalog::set_query(&state, query).await,
        AppCommand::RefreshLibrary => catalog::refresh(&state).await,
        AppCommand::ImportPath(path) => import::import_path(&state, path).await,

        AppCommand::PlayTrack(track_id) => playback::play_track(&state, track_id).await,
        AppCommand::TogglePlayback => playback::toggle(&state).await,
        AppCommand::Seek(position) => playback::seek(&state, position).await,
        AppCommand::Previous => playback::previous(&state).await,
        AppCommand::Skip => playback::skip(&state).await,
        AppCommand::RefreshPlayback => playback::refresh(&state).await,

        AppCommand::ActivateTracklistEntry(position) => tracklist::activate(&state, position).await,
        AppCommand::ClearTracklist => tracklist::clear(&state).await,
        AppCommand::RestartCurrentTrack => tracklist::restart_current(&state).await,

        AppCommand::StartPairingServer => replication::start_pairing_server(app, &state).await,
        AppCommand::CancelPairingServer => replication::cancel_pairing_server(app, &state).await,
        AppCommand::SyncLibrary => replication::sync_library(&state).await,
        AppCommand::DownloadTrack { track_id } => {
            replication::download_track(&state, track_id).await
        }
        AppCommand::DownloadTracks { track_ids } => {
            replication::download_tracks(&state, track_ids).await
        }
        AppCommand::RefreshAllPeerStatuses => replication::refresh_peer_statuses(&state).await,

        AppCommand::ToggleTrackTag { track_id, tag_id } => {
            tags::toggle_track_tag(&state, track_id, tag_id).await
        }
        AppCommand::CreateTag { name, track_id } => tags::create(&state, name, track_id).await,
        AppCommand::RenameTag { tag_id, name } => tags::rename(&state, tag_id, name).await,
        AppCommand::DeleteTag { tag_id } => tags::delete(&state, tag_id).await,
        AppCommand::AddTracksToTag { tag_id, track_ids } => {
            tags::add_tracks(&state, tag_id, track_ids).await
        }
        AppCommand::SetTagFilter { tag_ids } => tags::set_filter(&state, tag_ids).await,
    }
}
