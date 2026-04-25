#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Icon {
    Menu,
    PanelSearch,
    PanelTags,
    PanelTracklist,
    PlayerNext,
    PlayerPause,
    PlayerPlay,
    PlayerPrevious,
    PlayerRepeat,
    PlayerShuffle,
    WindowClose,
    WindowMaximize,
    WindowMinimize,
}

impl Icon {
    pub(crate) const fn asset_path(self) -> &'static str {
        match self {
            Self::Menu => "icons/menu.svg",
            Self::PanelSearch => "icons/panel-search.svg",
            Self::PanelTags => "icons/panel-tags.svg",
            Self::PanelTracklist => "icons/panel-tracklist.svg",
            Self::PlayerNext => "icons/player-next.svg",
            Self::PlayerPause => "icons/player-pause.svg",
            Self::PlayerPlay => "icons/player-play.svg",
            Self::PlayerPrevious => "icons/player-previous.svg",
            Self::PlayerRepeat => "icons/player-repeat.svg",
            Self::PlayerShuffle => "icons/player-shuffle.svg",
            Self::WindowClose => "icons/window-close.svg",
            Self::WindowMaximize => "icons/window-maximize.svg",
            Self::WindowMinimize => "icons/window-minimize.svg",
        }
    }
}
