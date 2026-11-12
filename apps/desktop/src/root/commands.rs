//! Dispatch of commands to the app core, and the playback and tracklist commands built on it.

use gpui::ScrollStrategy;
use tape_app::{AppCommand, SetupCommand};

use super::TapeRoot;

impl TapeRoot {
    pub(crate) fn dispatch(&mut self, command: AppCommand) {
        let Some(commands) = self.app_commands.as_ref() else {
            self.local_error = Some("app commands are not available in the active mode".to_owned());
            return;
        };

        // A new listing starts at its top; a refresh of the same one stays put.
        if matches!(
            command,
            AppCommand::ShowTracks { .. }
                | AppCommand::ShowAlbums { .. }
                | AppCommand::ShowArtists
                | AppCommand::OpenAlbum(_)
                | AppCommand::OpenArtist(_)
                | AppCommand::ClosePage
                | AppCommand::SetTagFilter { .. }
                | AppCommand::SetLocalOnly(_)
        ) {
            self.track_scroll_handle
                .scroll_to_item(0, ScrollStrategy::Top);
        }

        // Dispatch only enqueues: the command runs on the app's controller task,
        // results arrive through the view-model subscriptions and failures are
        // reported in `status_view.last_error`.
        if let Err(error) = commands.dispatch(command) {
            self.local_error = Some(error.to_string());
        }
    }

    pub(crate) fn dispatch_setup(&mut self, command: SetupCommand) {
        let Some(commands) = self.setup_commands.as_ref() else {
            self.local_error =
                Some("setup commands are not available in the active mode".to_owned());
            return;
        };

        if let Err(error) = commands.dispatch(command) {
            self.local_error = Some(error.to_string());
        }
    }

    pub(crate) fn activate_track_from_view(&mut self, track_id: impl Into<tape_core::TrackId>) {
        self.dispatch(AppCommand::PlayTrack(track_id.into()));
    }

    pub(crate) fn toggle_playback(&mut self) {
        self.dispatch(AppCommand::TogglePlayback);
    }

    pub(crate) fn seek_to(&mut self, position_ms: u64) {
        self.dispatch(AppCommand::Seek(position_ms));
    }

    pub(crate) fn skip_forward(&mut self) {
        self.dispatch(AppCommand::Skip);
    }

    pub(crate) fn previous_track(&mut self) {
        self.dispatch(AppCommand::Previous);
    }

    pub(crate) fn clear_tracklist(&mut self) {
        self.dispatch(AppCommand::ClearTracklist);
    }

    pub(crate) fn toggle_tracklist_panel(&mut self) {
        let was_open = self.is_tracklist_panel_open;
        self.is_tracklist_panel_open = !self.is_tracklist_panel_open;

        if !was_open && self.is_tracklist_panel_open {
            // Bring the current track into view.
            let head = self.tracklist_view.head.unwrap_or(0);
            self.tracklist_scroll_handle
                .scroll_to_item(head, ScrollStrategy::Center);
        }
    }
}
