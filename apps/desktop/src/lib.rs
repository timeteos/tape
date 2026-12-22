//! Desktop app initialization, platform shortcuts and window focus.

mod assets;
mod bug_report;
mod components;
pub mod files_dir;
mod helpers;
mod http;
mod icons;
pub mod logging;
#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
mod media_controls;
mod menus;
pub(crate) mod root;
mod telemetry;
mod theme;
pub mod updater;

use std::sync::{Arc, Mutex};

use gpui::prelude::*;
use gpui::{
    App, Bounds, Focusable, KeyBinding, TitlebarOptions, WindowBackgroundAppearance, WindowBounds,
    WindowDecorations, WindowOptions, actions, point, px, size,
};
use tape_app::{AppError, TapeApp};
use tape_player::desktop::{AirPlaySpeakers, OutputSelection};

use crate::assets::UiAssets;
use crate::helpers::secondary_binding;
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
        Self::new(error.to_string())
    }
}

actions!(
    tape_ui,
    [
        ToggleFilters,
        ToggleTracklist,
        OpenSearch,
        TogglePlayback,
        Dismiss,
        Quit,
        OpenSettings,
        ReportProblem,
        ImportMusic,
        ReceiveMusic,
        Hide,
        HideOthers,
        ShowAll,
        Minimize,
        Zoom,
        EditMetadata,
        SaveEdit,
        CancelEdit,
        FocusNextField,
        FocusPreviousField,
    ]
);

#[cfg(feature = "frame-overlay")]
actions!(tape_ui, [ToggleFrameOverlay, ResetFrameOverlayStats]);

#[cfg(target_os = "windows")]
pub use crate::assets::local_app_data;
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub use crate::assets::xdg_data_home;
pub const DESKTOP_APP_ID: &str = "com.timo_obrecht.tape";

/// Runs the window. `speakers` must live as long as the app does.
/// Returns any pending update work after the window closes.
pub fn run(
    app_shell: TapeApp,
    files_dir: files_dir::FilesDirConfig,
    outputs: OutputSelection,
    speakers: Option<AirPlaySpeakers>,
    check_updates: bool,
) -> Result<Option<updater::RestartPlan>, UiError> {
    if let Some(data_dir) = app_shell.config().db_path.parent() {
        telemetry::start_run(data_dir);
    }
    let restart_target = Arc::new(Mutex::new(None));
    let restart_slot = restart_target.clone();
    gpui_platform::application()
        .with_assets(UiAssets::new())
        .run(move |cx: &mut App| {
            #[cfg(target_os = "windows")]
            cx.set_app_identity(DESKTOP_APP_ID, "Tape");
            assets::load_fonts(cx);
            #[cfg(any(target_os = "linux", target_os = "macos"))]
            media_controls::start(app_shell.clone(), cx);
            let closing = app_shell.clone();
            cx.on_app_quit(move |_| {
                closing.shutdown();
                telemetry::end_run();
                std::future::ready(())
            })
            .detach();
            // `secondary` is cmd on macOS and ctrl elsewhere.
            let keys = [
                secondary_binding("secondary-b", ToggleFilters, Some("Tape"), cx),
                secondary_binding("secondary-alt-b", ToggleTracklist, Some("Tape"), cx),
                secondary_binding("secondary-p", OpenSearch, Some("Tape"), cx),
                secondary_binding("secondary-f", OpenSearch, Some("Tape"), cx),
                secondary_binding("secondary-,", OpenSettings, Some("Tape"), cx),
                // Not in a text input: there, a space is text.
                KeyBinding::new("space", TogglePlayback, Some("Tape && !TapeTextInput")),
                // Escape closes what is on top; a focused input outside the
                // overlays has its own (below).
                KeyBinding::new("escape", Dismiss, Some("Tape && !TapeTextInput")),
                KeyBinding::new("escape", Dismiss, Some("TapeOverlay")),
                secondary_binding("secondary-i", EditMetadata, Some("Tape"), cx),
                // Forms: the metadata editor, Library care and the bug report.
                KeyBinding::new("enter", SaveEdit, Some("TapeEditor")),
                secondary_binding("secondary-enter", SaveEdit, Some("TapeEditor"), cx),
                KeyBinding::new("tab", FocusNextField, Some("TapeEditor")),
                KeyBinding::new("shift-tab", FocusPreviousField, Some("TapeEditor")),
                // The selected tag's header, inside "Tape".
                KeyBinding::new("escape", CancelEdit, Some("TapeTagHeader")),
                KeyBinding::new("enter", SaveEdit, Some("TapeTagHeader")),
            ];
            cx.bind_keys(keys);
            components::text_input::bind_keys(cx);
            components::selectable_text::bind_keys(cx);

            // No context: works in both the "Tape" and "TapeOverlay" key contexts.
            #[cfg(feature = "frame-overlay")]
            cx.bind_keys([
                KeyBinding::new("f12", ToggleFrameOverlay, None),
                KeyBinding::new("shift-f12", ResetFrameOverlayStats, None),
            ]);

            cx.on_action(|_: &Quit, cx| cx.quit());
            if cfg!(target_os = "linux") {
                // No context: works with a modal or text input focused too.
                cx.bind_keys([KeyBinding::new("ctrl-q", Quit, None)]);
            }
            if cfg!(target_os = "macos") {
                menus::init(cx);
                // macOS keeps an application running without windows; Tape
                // has a single window, so closing it quits.
                cx.on_window_closed(|cx, _| {
                    if cx.windows().is_empty() {
                        cx.quit();
                    }
                })
                .detach();
            }

            let bounds = Bounds::centered(None, size(px(1080.), px(720.)), cx);

            // Client-side window chrome: we draw our own decorations (rounded corners,
            // titlebar, window controls) instead of using the OS-provided ones.
            // `WindowBackgroundAppearance::Transparent` is required so the compositor
            // doesn't paint an opaque rectangle behind the window — without it the
            // rounded corners would be invisible against a solid backdrop.
            // The actual per-corner rounding is applied in root.rs and window_header.rs,
            // driven by `window.window_decorations()` tiling state so corners go square
            // when the window is maximized or tiled against a screen edge.
            let open_window = cx.open_window(
                WindowOptions {
                    focus: true,
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    titlebar: Some(TitlebarOptions {
                        title: Some("Tape".into()),
                        appears_transparent: true,
                        // macOS window buttons, centered in the header; the
                        // header leaves room for them (window_header.rs).
                        traffic_light_position: Some(point(px(9.), px(9.))),
                    }),
                    window_decorations: Some(WindowDecorations::Client),
                    window_background: WindowBackgroundAppearance::Transparent,
                    // Wayland compositors take the window's icon from the
                    // `<app_id>.desktop` file (scripts/install-linux.sh, website/install.sh).
                    app_id: Some(DESKTOP_APP_ID.into()),
                    ..Default::default()
                },
                move |window, cx| {
                    #[cfg(target_os = "windows")]
                    let media_controls =
                        media_controls::start_windows(app_shell.clone(), window, cx);
                    #[cfg(all(feature = "frame-overlay", debug_assertions))]
                    window.set_debug_frame_overlay_mode(gpui::DebugFrameOverlayMode::Full);
                    app_shell.set_window_active(window.is_window_active());
                    let view = cx.new(|cx| {
                        TapeRoot::new(
                            app_shell,
                            files_dir,
                            outputs,
                            speakers,
                            check_updates,
                            restart_slot,
                            cx,
                        )
                    });
                    view.focus_handle(cx).focus(window, cx);
                    // Restore focus to the nearest surviving ancestor when
                    // an input or selectable text leaves the element tree.
                    view.update(cx, |_, cx| {
                        #[cfg(target_os = "windows")]
                        cx.on_release(move |_, _| drop(media_controls)).detach();
                        cx.observe_window_activation(window, |this, window, _| {
                            this.app_shell.set_window_active(window.is_window_active());
                        })
                        .detach();
                        cx.observe_window_appearance(window, |_, _, cx| cx.notify())
                            .detach();
                        cx.on_focus_lost(window, |this, window, cx| {
                            window
                                .focus_lost_restore_target(cx)
                                .unwrap_or_else(|| this.focus_handle.clone())
                                .focus(window, cx);
                        })
                        .detach();
                    });
                    view
                },
            );
            cx.spawn(async move |_| {
                open_window.await.expect("failed to open GPUI window");
            })
            .detach();
        });

    Ok(restart_target
        .lock()
        .ok()
        .and_then(|mut guard| guard.take()))
}
