/// Declares the icons: each variant is drawn by `assets/icons/<file>.svg`,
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
    Person => "person",
    PlayerNext => "player_next",
    PlayerPause => "player_pause",
    PlayerPlay => "player_play",
    PlayerPrevious => "player_previous",
    Plus => "plus",
    Settings => "settings",
    Tag => "tag",
    Warning => "warning",
}

#[cfg(test)]
mod tests {
    use super::Icon;
    use std::path::Path;

    const HEADER: &str = r#"<svg width="16" height="16" viewBox="0 0 16 16" fill="none" xmlns="http://www.w3.org/2000/svg">"#;

    fn snake_case(name: &str) -> String {
        let mut out = String::new();
        for (i, c) in name.chars().enumerate() {
            if c.is_uppercase() && i > 0 {
                out.push('_');
            }
            out.push(c.to_ascii_lowercase());
        }
        out
    }

    /// The icon set follows one style guide (assets/icons/README.md).
    #[test]
    fn icons_follow_the_style_guide() {
        let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
        for icon in Icon::ALL {
            let path = icon.asset_path();
            assert_eq!(
                path,
                format!("icons/{}.svg", snake_case(&format!("{icon:?}"))),
                "{icon:?}: the file is named after the variant"
            );
            let svg = std::fs::read_to_string(assets.join(path))
                .unwrap_or_else(|error| panic!("{path}: {error}"));
            assert!(svg.starts_with(HEADER), "{path}: 16x16 grid header");
            for stroke_width in svg.split("stroke-width=\"").skip(1) {
                let width = stroke_width.split('"').next().unwrap();
                assert!(
                    width == "1.2" || (path.contains("player_") && width == "0.8"),
                    "{path}: stroke width {width}, expected 1.2"
                );
            }
            for element in svg.split('<').filter(|e| e.contains(" stroke=\"black\"")) {
                assert!(
                    element.contains(r#"stroke-linecap="round""#)
                        && element.contains(r#"stroke-linejoin="round""#),
                    "{path}: round stroke caps and joins"
                );
            }
            assert!(
                !svg.contains('#') && !svg.contains("currentColor"),
                "{path}: draw in black, the theme colors the icon"
            );
        }
    }

    /// Every file in assets/icons is declared as an `Icon`.
    #[test]
    fn no_unused_icon_files() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/icons");
        for entry in std::fs::read_dir(dir).unwrap() {
            let name = entry.unwrap().file_name().into_string().unwrap();
            if name.ends_with(".svg") {
                assert!(
                    Icon::ALL
                        .iter()
                        .any(|icon| icon.asset_path() == format!("icons/{name}")),
                    "{name} is not declared in icons.rs"
                );
            }
        }
    }
}
