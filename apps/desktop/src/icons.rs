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
    AudioOn => "audio_on",
    BookCopy => "book_copy",
    ChartBar => "chart_bar",
    Check => "check",
    ChevronDown => "chevron_down",
    ChevronLeft => "chevron_left",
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
    Home => "home",
    Import => "import",
    ListMusic => "list_music",
    LogOut => "log_out",
    MagnifyingGlass => "magnifying_glass",
    MonitorSmartphone => "monitor_smartphone",
    OsAndroid => "os_android",
    OsApple => "os_apple",
    OsLinux => "os_linux",
    OsWindows => "os_windows",
    Person => "person",
    PlayerNext => "player_next",
    PlayerPause => "player_pause",
    PlayerPlay => "player_play",
    PlayerPrevious => "player_previous",
    Plus => "plus",
    Repeat => "repeat",
    RepeatOne => "repeat_one",
    Settings => "settings",
    Shuffle => "shuffle",
    Tag => "tag",
    Warning => "warning",
}

#[cfg(test)]
mod tests;
