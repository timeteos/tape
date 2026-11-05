mod assets;
mod components;
mod helpers;
mod icons;
pub(crate) mod root;
mod theme;

use gpui::prelude::*;
use gpui::{
    App, Bounds, Focusable, KeyBinding, TitlebarOptions, WindowBackgroundAppearance, WindowBounds,
    WindowDecorations, WindowOptions, actions, px, size,
};
use tape_app::{AppError, TapeApp};

use crate::assets::UiAssets;
use crate::root::TapeRoot;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UiError {
    pub message: String,
}

impl UiError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl std::fmt::Display for UiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for UiError {}

impl From<AppError> for UiError {
    fn from(error: AppError) -> Self {
        Self::new(error.message)
    }
}

actions!(
    tape_ui,
    [
        ToggleFilters,
        ToggleTracklist,
        OpenSearch,
        TogglePlayback,
        ClearSearch,
    ]
);

#[cfg(feature = "frame-overlay")]
actions!(tape_ui, [ToggleFrameOverlay, ResetFrameOverlayStats]);

pub fn run(app_shell: TapeApp) -> Result<(), UiError> {
    gpui_platform::application()
        .with_assets(UiAssets::new())
        .run(move |cx: &mut App| {
            let closing = app_shell.clone();
            cx.on_app_quit(move |_| {
                closing.shutdown();
                std::future::ready(())
            })
            .detach();
            cx.bind_keys([
                KeyBinding::new("ctrl-b", ToggleFilters, Some("Tape")),
                KeyBinding::new("ctrl-alt-b", ToggleTracklist, Some("Tape")),
                KeyBinding::new("ctrl-p", OpenSearch, Some("Tape")),
                KeyBinding::new("space", TogglePlayback, Some("Tape")),
                KeyBinding::new("escape", ClearSearch, Some("TapeSearch")),
            ]);

            // No context: works in both the "Tape" and "TapeSearch" key contexts.
            #[cfg(feature = "frame-overlay")]
            cx.bind_keys([
                KeyBinding::new("f12", ToggleFrameOverlay, None),
                KeyBinding::new("shift-f12", ResetFrameOverlayStats, None),
            ]);

            let bounds = Bounds::centered(None, size(px(1080.), px(720.)), cx);

            // Client-side window chrome: we draw our own decorations (rounded corners,
            // titlebar, window controls) instead of using the OS-provided ones.
            // `WindowBackgroundAppearance::Transparent` is required so the compositor
            // doesn't paint an opaque rectangle behind the window — without it the
            // rounded corners would be invisible against a solid backdrop.
            // The actual per-corner rounding is applied in root.rs and window_header.rs,
            // driven by `window.window_decorations()` tiling state so corners go square
            // when the window is maximized or tiled against a screen edge.
            cx.open_window(
                WindowOptions {
                    focus: true,
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    titlebar: Some(TitlebarOptions {
                        title: Some("Tape".into()),
                        appears_transparent: true,
                        ..Default::default()
                    }),
                    window_decorations: Some(WindowDecorations::Client),
                    window_background: WindowBackgroundAppearance::Transparent,
                    ..Default::default()
                },
                move |window, cx| {
                    #[cfg(feature = "frame-overlay")]
                    window.set_debug_frame_overlay_mode(gpui::DebugFrameOverlayMode::Full);
                    let view = cx.new(|cx| TapeRoot::new(app_shell, cx));
                    view.focus_handle(cx).focus(window, cx);
                    view
                },
            )
            .map_err(|error| UiError::new(error.to_string()))
            .expect("failed to open GPUI window");
        });

    Ok(())
}
