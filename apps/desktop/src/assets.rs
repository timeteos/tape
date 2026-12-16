use std::borrow::Cow;
#[cfg(not(all(target_os = "windows", not(debug_assertions))))]
use std::fs;
use std::path::PathBuf;

use gpui::{App, AssetSource, SharedString};

pub(crate) struct UiAssets {
    #[cfg(not(all(target_os = "windows", not(debug_assertions))))]
    base: PathBuf,
}

impl UiAssets {
    pub(crate) fn new() -> Self {
        #[cfg(not(all(target_os = "windows", not(debug_assertions))))]
        let base = resolve_assets_dir();
        #[cfg(not(all(target_os = "windows", not(debug_assertions))))]
        log::debug!("using UI assets from {}", base.display());
        Self {
            #[cfg(not(all(target_os = "windows", not(debug_assertions))))]
            base,
        }
    }
}

#[cfg(not(all(target_os = "windows", not(debug_assertions))))]
fn resolve_assets_dir() -> PathBuf {
    let prefix = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent()?.parent().map(PathBuf::from));
    let dev_assets = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");

    #[cfg(any(target_os = "macos", target_os = "windows"))]
    if let Some(assets) = prefix
        .as_ref()
        .map(|p| p.join("Resources/assets"))
        .filter(|p| p.is_dir())
    {
        return assets;
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        // Prefer an explicit XDG_DATA_HOME when it has installed assets so a
        // custom XDG_DATA_HOME isn't shadowed by a stale ~/.local/share install.
        if let Some(assets) = explicit_xdg_data_home()
            .map(|data| data.join("tape/assets"))
            .filter(|p| p.is_dir())
        {
            return assets;
        }

        if let Some(assets) = prefix
            .as_ref()
            .map(|p| p.join("share/tape/assets"))
            .filter(|p| p.is_dir())
        {
            return assets;
        }

        if !dev_assets.is_dir()
            && let Some(assets) = xdg_data_home()
                .map(|data| data.join("tape/assets"))
                .filter(|p| p.is_dir())
        {
            return assets;
        }
    }

    dev_assets
}

/// Windows per-user local application data directory.
#[cfg(target_os = "windows")]
pub fn local_app_data() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
}

/// Returns `$XDG_DATA_HOME` only when it is set to an absolute path, as
/// required by the XDG Base Directory Specification.
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub(crate) fn explicit_xdg_data_home() -> Option<PathBuf> {
    std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
}

/// XDG data directory: `$XDG_DATA_HOME` (if absolute), otherwise `$HOME/.local/share`.
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub fn xdg_data_home() -> Option<PathBuf> {
    explicit_xdg_data_home()
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share")))
}

/// Target assets directory for installing or updating the binary at `exe_path`,
/// matching [`resolve_assets_dir`].
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
pub(crate) fn install_assets_dir(exe_path: &std::path::Path) -> Option<PathBuf> {
    if let Some(data) = explicit_xdg_data_home() {
        return Some(data.join("tape/assets"));
    }
    if let Some(prefix_assets) = exe_path
        .parent()
        .and_then(std::path::Path::parent)
        .map(|prefix| prefix.join("share/tape/assets"))
        .filter(|path| path.is_dir())
    {
        return Some(prefix_assets);
    }
    xdg_data_home().map(|data| data.join("tape/assets"))
}

#[cfg(not(all(target_os = "windows", not(debug_assertions))))]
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

// A release update replaces a single executable on Windows, including its icons.
#[cfg(all(target_os = "windows", not(debug_assertions)))]
impl AssetSource for UiAssets {
    fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
        let Some(name) = path.strip_prefix("icons/") else {
            return Ok(None);
        };
        Ok(crate::icons::Icon::EMBEDDED
            .iter()
            .find_map(|&(file, bytes)| (file == name).then_some(Cow::Borrowed(bytes))))
    }

    fn list(&self, path: &str) -> gpui::Result<Vec<SharedString>> {
        Ok(match path.trim_end_matches('/') {
            "" => vec!["icons".into()],
            "icons" => crate::icons::Icon::EMBEDDED
                .iter()
                .map(|&(file, _)| SharedString::from(file))
                .collect(),
            _ => Vec::new(),
        })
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
