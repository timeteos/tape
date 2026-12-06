//! The mark of the track the player has loaded, on each of its rows
//! wherever they are shown: in the file icon's place in the listing and on
//! album and artist pages, over the artwork in the search palette and the
//! tracklist, which have no file icon.

use gpui::prelude::*;
use gpui::{AbsoluteLength, AnyElement, px};
use tape_app::{PlaybackState, PlayerViewModel};
use tape_core::TrackId;

use crate::components::ui::{h_flex, icon};
use crate::icons::Icon;
use crate::root::TapeRoot;
use crate::theme::theme;

const ICON_SIZE: f32 = 14.;

/// A speaker while the track plays, a pause sign otherwise.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct NowPlaying {
    pub(crate) paused: bool,
}

impl NowPlaying {
    pub(crate) fn of(player: &PlayerViewModel) -> Self {
        Self {
            paused: player.state != PlaybackState::Playing,
        }
    }

    pub(crate) fn icon(self) -> AnyElement {
        let glyph = if self.paused {
            Icon::PlayerPause
        } else {
            Icon::AudioOn
        };
        icon(glyph, ICON_SIZE, theme().accent)
    }

    /// The icon and its size, as a painted row takes its file icon.
    pub(crate) fn indicator(self) -> (AnyElement, f32) {
        (self.icon(), ICON_SIZE)
    }

    /// The mark over artwork `size` wide with corners `radius`, in a
    /// `relative` parent.
    pub(crate) fn over_artwork(
        self,
        size: f32,
        radius: impl Into<AbsoluteLength> + Clone,
    ) -> AnyElement {
        h_flex()
            .absolute()
            .top_0()
            .left_0()
            .size(px(size))
            .rounded(radius)
            .justify_center()
            .bg(theme().bg_overlay)
            .child(self.icon())
            .into_any_element()
    }
}

impl TapeRoot {
    /// The mark of track `id` if the player has it loaded.
    pub(crate) fn now_playing(&self, id: &TrackId) -> Option<NowPlaying> {
        let player = self.player_view.as_ref()?;
        (player.track_id.as_ref() == Some(id)).then(|| NowPlaying::of(player))
    }

    /// The track the player has loaded and its mark.
    pub(crate) fn now_playing_track(&self) -> Option<(TrackId, NowPlaying)> {
        let player = self.player_view.as_ref()?;
        Some((player.track_id.clone()?, NowPlaying::of(player)))
    }
}
