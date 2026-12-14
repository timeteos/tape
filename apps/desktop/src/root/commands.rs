//! Dispatch of commands to the app core, and the playback and tracklist commands built on it.

use gpui::ScrollStrategy;
use tape_app::{
    AppCommand, CatalogVersion, OnboardingCommand, Order, Page, PlaybackCommand, PlayerVersion,
    Repeat,
};

use super::TapeRoot;

impl TapeRoot {
    /// Whether the command was sent; a failure is shown in `local_error`.
    pub(crate) fn dispatch(&mut self, command: AppCommand) -> bool {
        // Dispatch only enqueues: the command runs on the app's controller task,
        // results arrive through the view-model subscriptions and failures are
        // reported in `status_view.last_error`.
        let Some(commands) = self.app_commands.as_ref() else {
            self.local_error = Some("app commands are not available in the active mode".to_owned());
            return false;
        };
        match commands.dispatch(command) {
            Ok(()) => true,
            Err(error) => {
                self.local_error = Some(error.to_string());
                false
            }
        }
    }

    pub(crate) fn dispatch_onboarding(&mut self, command: OnboardingCommand) {
        let Some(commands) = self.onboarding_commands.as_ref() else {
            self.local_error =
                Some("onboarding commands are not available in the active mode".to_owned());
            return;
        };

        if let Err(error) = commands.dispatch(command) {
            self.local_error = Some(error.to_string());
        }
    }

    /// Plays the catalog view at `version`, or the collection in the side panel.
    pub(crate) fn play(
        &mut self,
        order: Order,
        panel_page: Option<&Page>,
        version: CatalogVersion,
    ) {
        let command = match panel_page {
            Some(page) => PlaybackCommand::PlayCollection(page.clone(), order),
            None => PlaybackCommand::Play { version, order },
        };
        self.dispatch(AppCommand::Playback(command));
    }

    pub(crate) fn toggle_playback(&mut self) {
        self.dispatch(AppCommand::Playback(PlaybackCommand::TogglePlayback));
    }

    pub(crate) fn seek_to(&mut self, version: PlayerVersion, position_ms: u64) {
        self.dispatch(AppCommand::Playback(PlaybackCommand::Seek {
            version,
            position_ms,
        }));
    }

    pub(crate) fn skip_forward(&mut self) {
        self.dispatch(AppCommand::Playback(PlaybackCommand::Skip));
    }

    pub(crate) fn previous_track(&mut self) {
        self.dispatch(AppCommand::Playback(PlaybackCommand::Previous));
    }

    pub(crate) fn clear_tracklist(&mut self) {
        self.dispatch(AppCommand::Playback(PlaybackCommand::ClearTracklist));
    }

    pub(crate) fn cycle_repeat(&mut self) {
        let next = match self.tracklist_view.repeat {
            Repeat::Off => Repeat::All,
            Repeat::All => Repeat::One,
            Repeat::One => Repeat::Off,
        };
        self.dispatch(AppCommand::Playback(PlaybackCommand::SetRepeat(next)));
    }

    pub(crate) fn toggle_tracklist_panel(&mut self) {
        let was_open = self.is_tracklist_panel_open;
        self.is_tracklist_panel_open = !self.is_tracklist_panel_open;

        if !self.is_tracklist_panel_open {
            self.tracklist_drag.clear();
        }
        if !was_open && self.is_tracklist_panel_open {
            let head = self.tracklist_view.head.unwrap_or(0);
            // Follow the current track again, unless its rows are there.
            if !self.tracklist_follows_head || !self.tracklist_view.visible_range.contains(&head) {
                self.requested_tracklist_page = None;
                self.tracklist_follows_head = true;
                self.dispatch(AppCommand::Playback(PlaybackCommand::ReadTracklistPage {
                    start: None,
                }));
            }
            // Bring the current track into view.
            self.tracklist_scroll_handle
                .scroll_to_item(head, ScrollStrategy::Center);
        }
    }
}
