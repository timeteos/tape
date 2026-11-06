#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Icon {
    AudioOn,
    BookCopy,
    ChevronDown,
    ChevronRight,
    Close,
    FolderOpen,
    GenericClose,
    GenericMaximize,
    GenericMinimize,
    GenericRestore,
    Hash,
    Import,
    MagnifyingGlass,
    PanelTags,
    PanelTracklist,
    Person,
    PlayerNext,
    PlayerPause,
    PlayerPlay,
    PlayerPrevious,
    Plus,
    Settings,
}

impl Icon {
    pub(crate) const fn asset_path(self) -> &'static str {
        match self {
            Self::AudioOn => "icons/audio_on.svg",
            Self::BookCopy => "icons/book_copy.svg",
            Self::ChevronDown => "icons/chevron_down.svg",
            Self::ChevronRight => "icons/chevron_right.svg",
            Self::Close => "icons/close.svg",
            Self::FolderOpen => "icons/folder-open.svg",
            Self::GenericClose => "icons/generic_close.svg",
            Self::GenericMaximize => "icons/generic_maximize.svg",
            Self::GenericMinimize => "icons/generic_minimize.svg",
            Self::GenericRestore => "icons/generic_restore.svg",
            Self::Hash => "icons/hash.svg",
            Self::Import => "icons/import.svg",
            Self::MagnifyingGlass => "icons/magnifying_glass.svg",
            Self::PanelTags => "icons/panel-tags.svg",
            Self::PanelTracklist => "icons/panel-tracklist.svg",
            Self::Person => "icons/person.svg",
            Self::PlayerNext => "icons/player-next.svg",
            Self::PlayerPause => "icons/player-pause.svg",
            Self::PlayerPlay => "icons/player-play.svg",
            Self::PlayerPrevious => "icons/player-previous.svg",
            Self::Plus => "icons/plus.svg",
            Self::Settings => "icons/settings.svg",
        }
    }
}
