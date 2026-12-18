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

            #[cfg(all(target_os = "windows", not(debug_assertions)))]
            pub(crate) const EMBEDDED: &[(&str, &[u8])] = &[
                $((concat!($file, ".svg"), include_bytes!(concat!("../../../assets/icons/", $file, ".svg"))),)*
            ];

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
    Broom => "broom",
    ChartBar => "chart_bar",
    Check => "check",
    ChevronDown => "chevron_down",
    ChevronLeft => "chevron_left",
    ChevronRight => "chevron_right",
    CircleInfo => "circle_info",
    CircleAlert => "circle_alert",
    Close => "close",
    Contrast => "contrast",
    Disconnected => "disconnected",
    Ellipsis => "ellipsis",
    FolderOpen => "folder_open",
    FolderPlus => "folder_plus",
    GenericClose => "generic_close",
    GenericMaximize => "generic_maximize",
    GenericMinimize => "generic_minimize",
    GenericRestore => "generic_restore",
    Hash => "hash",
    Home => "home",
    ListPlay => "list_play",
    MagnifyingGlass => "magnifying_glass",
    MessageLines => "message_lines",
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
    RecordStack => "record_stack",
    Repeat => "repeat",
    RepeatOne => "repeat_one",
    Settings => "settings",
    Shuffle => "shuffle",
    Sliders => "sliders",
    TrayDown => "tray_down",
    Trophy => "trophy",
    Warning => "warning",
    Waveform => "waveform",
}

#[cfg(test)]
mod tests;
