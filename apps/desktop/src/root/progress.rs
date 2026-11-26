//! The player's progress bar (display and drag) and the title, artist and album of the current track.

use gpui::{Pixels, SharedString, px};

use super::{ProgressInteractionState, TapeRoot};

impl TapeRoot {
    pub(crate) fn progress_ratio(&self) -> f32 {
        match self.progress_interaction {
            ProgressInteractionState::Dragging { version, ratio }
                if self
                    .player_view
                    .as_ref()
                    .is_some_and(|player| player.version == version) =>
            {
                ratio
            }
            _ => self
                .player_view
                .as_ref()
                .and_then(|player| {
                    player
                        .duration_ms
                        .map(|duration_ms| (player.position.now(), duration_ms))
                })
                .map(|duration_ms| {
                    if duration_ms.1 == 0 {
                        0.0
                    } else {
                        duration_ms.0 as f32 / duration_ms.1 as f32
                    }
                })
                .unwrap_or(0.0)
                .clamp(0.0, 1.0),
        }
    }

    pub(crate) fn progress_display_position_ms(&self) -> u64 {
        match self.progress_interaction {
            ProgressInteractionState::Dragging { version, ratio }
                if self
                    .player_view
                    .as_ref()
                    .is_some_and(|player| player.version == version) =>
            {
                self.player_view
                    .as_ref()
                    .and_then(|player| player.duration_ms)
                    .map(|duration_ms| {
                        ((duration_ms as f32) * ratio.clamp(0.0, 1.0)).round() as u64
                    })
                    .unwrap_or_else(|| {
                        self.player_view
                            .as_ref()
                            .map_or(0, |player| player.position.now())
                    })
            }
            _ => self
                .player_view
                .as_ref()
                .map_or(0, |player| player.position.now()),
        }
    }

    pub(crate) fn progress_ratio_for_position(&self, position: gpui::Point<Pixels>) -> Option<f32> {
        let bounds = self.progress_bar_bounds?;
        if bounds.size.width <= px(0.0) {
            return None;
        }

        Some(((position.x - bounds.origin.x) / bounds.size.width).clamp(0.0, 1.0))
    }

    pub(crate) fn start_progress_drag(&mut self, position: gpui::Point<Pixels>) {
        let Some(version) = self
            .player_view
            .as_ref()
            .filter(|player| player.duration_ms.is_some())
            .map(|player| player.version)
        else {
            return;
        };

        if let Some(ratio) = self.progress_ratio_for_position(position) {
            self.progress_interaction = ProgressInteractionState::Dragging { version, ratio };
        }
    }

    pub(crate) fn update_progress_drag(&mut self, position: gpui::Point<Pixels>) {
        let ProgressInteractionState::Dragging { version, .. } = self.progress_interaction else {
            return;
        };
        if !self
            .player_view
            .as_ref()
            .is_some_and(|player| player.version == version)
        {
            self.progress_interaction = ProgressInteractionState::Idle;
            return;
        }

        if let Some(ratio) = self.progress_ratio_for_position(position) {
            self.progress_interaction = ProgressInteractionState::Dragging { version, ratio };
        }
    }

    pub(crate) fn finish_progress_drag(&mut self, position: gpui::Point<Pixels>) {
        let ProgressInteractionState::Dragging { version, ratio } = self.progress_interaction
        else {
            return;
        };

        let ratio = self.progress_ratio_for_position(position).unwrap_or(ratio);
        self.progress_interaction = ProgressInteractionState::Idle;

        let Some(duration_ms) = self
            .player_view
            .as_ref()
            .filter(|player| player.version == version)
            .and_then(|player| player.duration_ms)
        else {
            return;
        };

        let target_position_ms = ((duration_ms as f32) * ratio.clamp(0.0, 1.0)).round() as u64;
        self.seek_to(version, target_position_ms);
    }

    pub(crate) fn current_track_title(&self) -> Option<SharedString> {
        self.player_view
            .as_ref()
            .filter(|player| !player.title.is_empty())
            .map(|player| SharedString::from(player.title.clone()))
    }

    pub(crate) fn current_track_artist(&self) -> Option<SharedString> {
        self.player_view
            .as_ref()
            .filter(|player| !player.artist.is_empty())
            .map(|player| SharedString::from(player.artist.clone()))
    }

    pub(crate) fn current_track_album(&self) -> Option<SharedString> {
        self.player_view
            .as_ref()
            .and_then(|player| player.album.as_ref())
            .filter(|album| !album.is_empty())
            .map(|album| SharedString::from(album.clone()))
    }
}
