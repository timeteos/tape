mod assets;
mod components;
mod helpers;
mod icons;
pub(crate) mod root;
mod theme;

use gpui::prelude::*;
use gpui::{
    App, Application, Bounds, Focusable, KeyBinding, TitlebarOptions, WindowBounds,
    WindowDecorations, WindowOptions, actions, px, size,
};
use tape_app::{AppError, AppShell};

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

pub fn run(app_shell: AppShell) -> Result<(), UiError> {
    Application::new()
        .with_assets(UiAssets::new())
        .run(move |cx: &mut App| {
            cx.bind_keys([
                KeyBinding::new("ctrl-b", ToggleFilters, Some("Tape")),
                KeyBinding::new("ctrl-alt-b", ToggleTracklist, Some("Tape")),
                KeyBinding::new("ctrl-p", OpenSearch, Some("Tape")),
                KeyBinding::new("space", TogglePlayback, Some("Tape")),
                KeyBinding::new("escape", ClearSearch, Some("TapeSearch")),
            ]);

            let bounds = Bounds::centered(None, size(px(1080.), px(720.)), cx);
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
                    ..Default::default()
                },
                move |window, cx| {
                    let view = cx.new(|cx| TapeRoot::new(app_shell, cx));
                    view.focus_handle(cx).focus(window);
                    view
                },
            )
            .map_err(|error| UiError::new(error.to_string()))
            .expect("failed to open GPUI window");
        });

    Ok(())
}
