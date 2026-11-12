use tape_player::Command;

use crate::catalog::tags;
use crate::commands::AppCommand;
use crate::devices::{self, leave};
use crate::playback;
use crate::state::app::AppState;
use crate::state::catalog_state::{CatalogState, Page, Shown};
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
        // These only say what to show: the views follow, computed by the
        // session's projections, and the next command does not wait.
        AppCommand::SearchPalette(text) => {
            state.projections().search(text);
            Ok(())
        }
        AppCommand::ShowTracks { sort, range } => {
            state.update_catalog_state(|catalog| catalog.show(Shown::Tracks { sort, range }));
            Ok(())
        }
        AppCommand::ShowAlbums { sort } => {
            state.update_catalog_state(|catalog| catalog.show(Shown::Albums { sort }));
            Ok(())
        }
        AppCommand::ShowArtists => {
            state.update_catalog_state(|catalog| catalog.show(Shown::Artists));
            Ok(())
        }
        AppCommand::OpenAlbum(id) => {
            state.update_catalog_state(|catalog| catalog.open(Page::Album(id)));
            Ok(())
        }
        AppCommand::OpenArtist(id) => {
            state.update_catalog_state(|catalog| catalog.open(Page::Artist(id)));
            Ok(())
        }
        AppCommand::ClosePage => {
            state.update_catalog_state(CatalogState::close_page);
            Ok(())
        }
        AppCommand::SetTrackRange(range) => {
            state.update_catalog_state(|catalog| catalog.set_track_range(range));
            Ok(())
        }
        AppCommand::SetLocalOnly(local_only) => {
            state.update_catalog_state(|catalog| catalog.set_local_only(local_only));
            Ok(())
        }
        AppCommand::RefreshLibrary => {
            state.data_changed();
            Ok(())
        }
        AppCommand::ImportPath(path) => crate::files::imports::import(&state, path),
        AppCommand::CancelImports => {
            crate::files::imports::cancel(&state);
            Ok(())
        }

        AppCommand::PlayTrack(track_id) => playback::play_track(&state, track_id).await,
        AppCommand::PlayTrackShuffled(track_id) => {
            playback::play_track_shuffled(&state, track_id).await
        }
        AppCommand::PlayNext(track_id) => playback::play_next(&state, track_id).await,
        AppCommand::AddToQueue(track_id) => playback::add_to_queue(&state, track_id).await,
        AppCommand::TogglePlayback => {
            playback::transport(&state, Command::Toggle).await;
            Ok(())
        }
        AppCommand::Seek(position) => {
            playback::transport(&state, Command::Seek(position)).await;
            Ok(())
        }
        AppCommand::Previous => {
            playback::transport(&state, Command::Previous).await;
            Ok(())
        }
        AppCommand::Skip => {
            playback::transport(&state, Command::Next).await;
            Ok(())
        }

        AppCommand::ActivateTracklistEntry(position) => {
            playback::transport(&state, Command::Jump(position)).await;
            Ok(())
        }
        AppCommand::SwapTracklistEntries(a, b) => {
            playback::transport(&state, Command::Swap(a, b)).await;
            Ok(())
        }
        AppCommand::ClearTracklist => {
            playback::transport(&state, Command::Clear).await;
            Ok(())
        }
        AppCommand::ActivateQueuedEntry(index) => {
            playback::transport(&state, Command::JumpAdded(index)).await;
            Ok(())
        }
        AppCommand::SwapQueuedEntries(a, b) => {
            playback::transport(&state, Command::SwapAdded(a, b)).await;
            Ok(())
        }
        AppCommand::RemoveQueuedEntry(index) => {
            playback::transport(&state, Command::RemoveAdded(index)).await;
            Ok(())
        }
        AppCommand::ClearQueue => {
            playback::transport(&state, Command::ClearAdded).await;
            Ok(())
        }
        AppCommand::RestartCurrentTrack => {
            playback::restart_current(&state).await;
            Ok(())
        }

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

        AppCommand::Download(scope) => crate::files::downloads::download(&state, scope).await,
        AppCommand::CancelDownloads(scope) => crate::files::downloads::cancel(&state, &scope).await,
        AppCommand::CancelAllDownloads => {
            crate::files::downloads::cancel_all(&state).await;
            Ok(())
        }
        AppCommand::ClearDownloadFailures => {
            crate::files::downloads::clear_failures(&state);
            Ok(())
        }
        AppCommand::DeleteFiles(scope) => crate::files::cleanup::delete_files(&state, scope).await,
    }
}
