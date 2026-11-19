use std::borrow::Cow;
use std::fs;
use std::path::PathBuf;

use gpui::{App, AssetSource, SharedString};

pub(crate) struct UiAssets {
    base: PathBuf,
}

impl UiAssets {
    pub(crate) fn new() -> Self {
        let bundled = std::env::current_exe()
            .ok()
            .and_then(|exe| {
                exe.parent()?
                    .parent()
                    .map(|contents| contents.join("Resources/assets"))
            })
            .filter(|assets| assets.is_dir());
        Self {
            base: bundled
                .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets")),
        }
    }
}

impl AssetSource for UiAssets {
    fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
        fs::read(self.base.join(path))
            .map(|bytes| Some(Cow::Owned(bytes)))
            .map_err(Into::into)
    }

    fn list(&self, path: &str) -> gpui::Result<Vec<SharedString>> {
        fs::read_dir(self.base.join(path))
            .map(|entries| {
                entries
                    .filter_map(|entry| {
                        entry
                            .ok()
                            .and_then(|entry| entry.file_name().into_string().ok())
                            .map(SharedString::from)
                    })
                    .collect()
            })
            .map_err(Into::into)
    }
}

/// The UI font's family, named on the window's root element and on what
/// GPUI lays out outside it (tooltips, drag previews).
pub(crate) const FONT_FAMILY: &str = "IBM Plex Sans";

/// The font of what a machine counts: times, years, numbers, counts.
pub(crate) const MONO_FONT_FAMILY: &str = "IBM Plex Mono";

/// [`FONT_FAMILY`] and [`MONO_FONT_FAMILY`], in the binary (`assets/fonts`):
/// the weights the UI uses.
const FONTS: [&[u8]; 7] = [
    include_bytes!("../../../assets/fonts/IBMPlexMono-Regular.ttf"),
    include_bytes!("../../../assets/fonts/IBMPlexMono-Medium.ttf"),
    include_bytes!("../../../assets/fonts/IBMPlexMono-SemiBold.ttf"),
    include_bytes!("../../../assets/fonts/IBMPlexSans-Regular.ttf"),
    include_bytes!("../../../assets/fonts/IBMPlexSans-Medium.ttf"),
    include_bytes!("../../../assets/fonts/IBMPlexSans-SemiBold.ttf"),
    include_bytes!("../../../assets/fonts/IBMPlexSans-Bold.ttf"),
];

/// Add [`FONT_FAMILY`] to the fonts text can use. Without it, every text run
/// would look the family up among the system's fonts, and through each
/// fallback family where it is not installed.
pub(crate) fn load_fonts(cx: &App) {
    let fonts = FONTS.iter().map(|font| Cow::Borrowed(*font)).collect();
    if let Err(error) = cx.text_system().add_fonts(fonts) {
        log::error!("could not load the UI font: {error}");
    }
}
