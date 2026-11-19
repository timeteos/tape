/// Declares the icons: each variant is drawn by the shared `assets/icons/<file>.svg` at the workspace root,
/// where `<file>` is the variant name in snake_case.
macro_rules! icons {
    ($($variant:ident => $file:literal,)*) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub(crate) enum Icon {
            $($variant,)*
        }

        impl Icon {
            #[cfg(test)]
            const ALL: &[Icon] = &[$(Self::$variant,)*];

            pub(crate) const fn asset_path(self) -> &'static str {
                match self {
                    $(Self::$variant => concat!("icons/", $file, ".svg"),)*
                }
            }
        }
    };
}

icons! {
    ArrowDown => "arrow_down",
    ArrowLeft => "arrow_left",
    AudioOn => "audio_on",
    BookCopy => "book_copy",
    Check => "check",
    ChevronDown => "chevron_down",
    ChevronRight => "chevron_right",
    CircleAlert => "circle_alert",
    Close => "close",
    CloudDownload => "cloud_download",
    Disconnected => "disconnected",
    FolderOpen => "folder_open",
    GenericClose => "generic_close",
    GenericMaximize => "generic_maximize",
    GenericMinimize => "generic_minimize",
    GenericRestore => "generic_restore",
    Hash => "hash",
    Import => "import",
    ListMusic => "list_music",
    MagnifyingGlass => "magnifying_glass",
    PanelLeftClose => "panel_left_close",
    PanelLeftOpen => "panel_left_open",
    Person => "person",
    PlayerNext => "player_next",
    PlayerPause => "player_pause",
    PlayerPlay => "player_play",
    PlayerPrevious => "player_previous",
    Plus => "plus",
    Settings => "settings",
    Shuffle => "shuffle",
    Tag => "tag",
    Warning => "warning",
}

#[cfg(test)]
mod tests;
