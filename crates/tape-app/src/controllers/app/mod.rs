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

pub(crate) fn handle(app: &TapeApp, state: AppState, command: AppCommand) -> Result<(), AppError> {
    match command {
        AppCommand::SetSearchQuery(query) => search::set_query(&state, query),
        AppCommand::SetCatalogQuery(query) => catalog::set_query(app, &state, query),
        AppCommand::RefreshLibrary => catalog::refresh(app, &state),
        AppCommand::ImportPath(path) => import::import_path(&state, path),

        AppCommand::PlayTrack(track_id) => playback::play_track(app, &state, track_id),
        AppCommand::TogglePlayback => playback::toggle(app, &state),
        AppCommand::Seek(position) => playback::seek(app, &state, position),
        AppCommand::Previous => playback::previous(app, &state),
        AppCommand::Skip => playback::skip(app, &state),
        AppCommand::RefreshPlayback => playback::refresh(app, &state),

        AppCommand::ActivateTracklistEntry(position) => tracklist::activate(&state, position),
        AppCommand::ClearTracklist => tracklist::clear(&state),
        AppCommand::RestartCurrentTrack => tracklist::restart_current(&state),

        AppCommand::StartPairingServer => replication::start_pairing_server(app, &state),
        AppCommand::CancelPairingServer => replication::cancel_pairing_server(app, &state),
        AppCommand::SyncLibrary => replication::sync_library(&state),
        AppCommand::DownloadTrack { track_id } => {
            replication::download_track(app, &state, track_id)
        }
        AppCommand::DownloadTracks { track_ids } => {
            replication::download_tracks(app, &state, track_ids)
        }
        AppCommand::RefreshAllPeerStatuses => replication::refresh_peer_statuses(&state),

        AppCommand::ToggleTrackTag { track_id, tag_id } => {
            tags::toggle_track_tag(app, &state, track_id, tag_id)
        }
        AppCommand::CreateTag { name, track_id } => tags::create(app, &state, name, track_id),
        AppCommand::RenameTag { tag_id, name } => tags::rename(app, &state, tag_id, name),
        AppCommand::DeleteTag { tag_id } => tags::delete(app, &state, tag_id),
        AppCommand::AddTracksToTag { tag_id, track_ids } => {
            tags::add_tracks(app, &state, tag_id, track_ids)
        }
        AppCommand::SetTagFilter { tag_ids } => tags::set_filter(app, &state, tag_ids),
    }
}
