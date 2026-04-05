mod assets;
mod icons;

use gpui::prelude::*;
use gpui::{
    App, Application, Bounds, Context, FocusHandle, Focusable, KeyBinding, KeyDownEvent,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ObjectFit, Pixels, Render,
    SharedString, TitlebarOptions, Window, WindowBounds, WindowControlArea, WindowDecorations,
    WindowOptions, actions, canvas, div, img, px, relative, rgb, rgba, size, svg,
};
use tape_app::{
    AppError, AppShell, AppViewModel, LibraryGroupBy, TrackRowViewModel, TrackSortAttribute,
};
use tape_playback::PlaybackStatus;

use crate::assets::UiAssets;
use crate::icons::Icon;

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

// TODO(ui-maint): split this monolithic root view into smaller modules once the surface
// stabilizes. It currently owns window chrome, player controls, library list and modal state.
struct TapeRoot {
    app_shell: AppShell,
    focus_handle: FocusHandle,
    view_model: AppViewModel,
    search_query: String,
    search_draft: String,
    is_search_modal_open: bool,
    is_filter_panel_open: bool,
    is_tracklist_panel_open: bool,
    shuffle_enabled: bool,
    repeat_enabled: bool,
    progress_interaction: ProgressInteractionState,
    progress_bar_bounds: Option<Bounds<Pixels>>,
    local_error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum ProgressInteractionState {
    Idle,
    Dragging { ratio: f32 },
}

impl TapeRoot {
    fn new(app_shell: AppShell, cx: &mut Context<Self>) -> Self {
        let view_model = app_shell.view();
        let this = Self {
            app_shell,
            focus_handle: cx.focus_handle(),
            search_query: view_model.search_query.clone(),
            search_draft: view_model.search_query.clone(),
            view_model,
            is_search_modal_open: false,
            is_filter_panel_open: false,
            is_tracklist_panel_open: false,
            shuffle_enabled: false,
            repeat_enabled: false,
            progress_interaction: ProgressInteractionState::Idle,
            progress_bar_bounds: None,
            local_error: None,
        };

        let mut view_updates = this.app_shell.subscribe();
        cx.spawn(async move |this, cx| {
            loop {
                if view_updates.changed().await.is_err() {
                    break;
                }

                let next_view = view_updates.borrow().clone();
                let _ = this.update(cx, |this, cx| {
                    this.search_query = next_view.search_query.clone();
                    if !this.is_search_modal_open {
                        this.search_draft = next_view.search_query.clone();
                    }
                    this.view_model = next_view;
                    this.local_error = None;
                    cx.notify();
                });
            }
        })
        .detach();

        this
    }

    fn play_track_by_id(&mut self, track_id: impl Into<tape_core::TrackId>) {
        if let Err(error) = self.app_shell.play_track(track_id.into()) {
            self.local_error = Some(error.message);
        }
    }

    fn toggle_playback(&mut self) {
        if let Err(error) = self.app_shell.toggle_playback() {
            self.local_error = Some(error.message);
        }
    }

    fn seek_to(&mut self, position_ms: u64) {
        if let Err(error) = self.app_shell.seek_playback(position_ms) {
            self.local_error = Some(error.message);
        }
    }

    fn skip_forward(&mut self) {
        if let Err(error) = self.app_shell.skip_playback() {
            self.local_error = Some(error.message);
        }
    }

    fn restart_current_track(&mut self) {
        if let Err(error) = self.app_shell.restart_current_track() {
            self.local_error = Some(error.message);
        }
    }

    fn open_search_modal(&mut self) {
        self.search_draft = self.search_query.clone();
        self.is_search_modal_open = true;
    }

    fn close_search_modal(&mut self) {
        self.is_search_modal_open = false;
    }

    fn apply_search(&mut self) {
        self.search_query = self.search_draft.trim().to_owned();
        if let Err(error) = self.app_shell.set_search_query(self.search_query.clone()) {
            self.local_error = Some(error.message);
        }
        self.close_search_modal();
    }

    fn update_sort(&mut self, attribute: TrackSortAttribute) {
        if let Err(error) = self.app_shell.toggle_sort(attribute) {
            self.local_error = Some(error.message);
        }
    }

    fn progress_ratio(&self) -> f32 {
        match self.progress_interaction {
            ProgressInteractionState::Dragging { ratio } => ratio,
            ProgressInteractionState::Idle => self
                .view_model
                .player
                .duration_ms
                .map(|duration_ms| {
                    if duration_ms == 0 {
                        0.0
                    } else {
                        self.view_model.player.position_ms as f32 / duration_ms as f32
                    }
                })
                .unwrap_or(0.0)
                .clamp(0.0, 1.0),
        }
    }

    fn progress_display_position_ms(&self) -> u64 {
        match self.progress_interaction {
            ProgressInteractionState::Dragging { ratio } => self
                .view_model
                .player
                .duration_ms
                .map(|duration_ms| ((duration_ms as f32) * ratio.clamp(0.0, 1.0)).round() as u64)
                .unwrap_or(self.view_model.player.position_ms),
            ProgressInteractionState::Idle => self.view_model.player.position_ms,
        }
    }

    fn progress_ratio_for_position(&self, position: gpui::Point<Pixels>) -> Option<f32> {
        let bounds = self.progress_bar_bounds?;
        if bounds.size.width <= px(0.0) {
            return None;
        }

        Some(((position.x - bounds.origin.x) / bounds.size.width).clamp(0.0, 1.0))
    }

    fn start_progress_drag(&mut self, position: gpui::Point<Pixels>) {
        if self.view_model.player.duration_ms.is_none() {
            return;
        }

        if let Some(ratio) = self.progress_ratio_for_position(position) {
            self.progress_interaction = ProgressInteractionState::Dragging { ratio };
        }
    }

    fn update_progress_drag(&mut self, position: gpui::Point<Pixels>) {
        if !matches!(
            self.progress_interaction,
            ProgressInteractionState::Dragging { .. }
        ) {
            return;
        }

        if let Some(ratio) = self.progress_ratio_for_position(position) {
            self.progress_interaction = ProgressInteractionState::Dragging { ratio };
        }
    }

    fn finish_progress_drag(&mut self, position: gpui::Point<Pixels>) {
        let ProgressInteractionState::Dragging { .. } = self.progress_interaction else {
            return;
        };

        let ratio = self.progress_ratio_for_position(position).or_else(|| {
            match self.progress_interaction {
                ProgressInteractionState::Dragging { ratio } => Some(ratio),
                ProgressInteractionState::Idle => None,
            }
        });

        self.progress_interaction = ProgressInteractionState::Idle;

        let Some(ratio) = ratio else {
            return;
        };

        let Some(duration_ms) = self.view_model.player.duration_ms else {
            return;
        };

        let target_position_ms = ((duration_ms as f32) * ratio.clamp(0.0, 1.0)).round() as u64;
        self.seek_to(target_position_ms);
    }

    fn current_track_title(&self) -> Option<SharedString> {
        (!self.view_model.player.title.is_empty())
            .then(|| SharedString::from(self.view_model.player.title.clone()))
    }

    fn current_track_artist(&self) -> Option<SharedString> {
        (!self.view_model.player.artist.is_empty())
            .then(|| SharedString::from(self.view_model.player.artist.clone()))
    }

    fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // TODO(ui-maint): replace this manual text editing with a proper GPUI text input once
        // we need selection, IME, clipboard and richer search interactions.
        if !self.is_search_modal_open {
            return;
        }

        let key = event.keystroke.key.as_str();
        match key {
            "escape" => {
                self.close_search_modal();
                cx.stop_propagation();
                cx.notify();
            }
            "enter" => {
                self.apply_search();
                cx.stop_propagation();
                cx.notify();
            }
            "backspace" => {
                self.search_draft.pop();
                cx.stop_propagation();
                cx.notify();
            }
            _ => {
                let modifiers = event.keystroke.modifiers;
                let allows_text = !modifiers.control
                    && !modifiers.alt
                    && !modifiers.platform
                    && !modifiers.function;

                if allows_text {
                    if let Some(text) = &event.keystroke.key_char {
                        if !text.chars().any(char::is_control) {
                            self.search_draft.push_str(text);
                            cx.stop_propagation();
                            cx.notify();
                        }
                    }
                }
            }
        }
    }

    fn toggle_filters_action(
        &mut self,
        _: &ToggleFilters,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.is_filter_panel_open = !self.is_filter_panel_open;
        cx.notify();
    }

    fn toggle_tracklist_action(
        &mut self,
        _: &ToggleTracklist,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.is_tracklist_panel_open = !self.is_tracklist_panel_open;
        cx.notify();
    }

    fn open_search_action(&mut self, _: &OpenSearch, _window: &mut Window, cx: &mut Context<Self>) {
        self.open_search_modal();
        cx.notify();
    }

    fn clear_search_action(
        &mut self,
        _: &ClearSearch,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_search_modal_open {
            self.close_search_modal();
            cx.stop_propagation();
            cx.notify();
        }
    }

    fn toggle_playback_action(
        &mut self,
        _: &TogglePlayback,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toggle_playback();
        cx.notify();
    }

    fn handle_global_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !matches!(
            self.progress_interaction,
            ProgressInteractionState::Dragging { .. }
        ) || !event.dragging()
        {
            return;
        }

        self.update_progress_drag(event.position);
        cx.notify();
    }

    fn handle_global_mouse_up(
        &mut self,
        event: &MouseUpEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.button != MouseButton::Left {
            return;
        }

        if matches!(
            self.progress_interaction,
            ProgressInteractionState::Dragging { .. }
        ) {
            self.finish_progress_drag(event.position);
            cx.notify();
        }
    }

    fn header_button(
        id: &'static str,
        label: impl Into<SharedString>,
        active: bool,
        on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
    ) -> gpui::AnyElement {
        div()
            .id(id)
            .px_3()
            .py_2()
            .bg(if active { rgb(0x26303c) } else { rgb(0x12161d) })
            .hover(|style| style.bg(rgb(0x202833)))
            .rounded_md()
            .cursor_pointer()
            .text_color(rgb(0xede8dd))
            .child(label.into())
            .on_click(on_click)
            .into_any_element()
    }

    fn icon_button(
        id: &'static str,
        icon: Icon,
        active: bool,
        on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
    ) -> gpui::AnyElement {
        div()
            .id(id)
            .w(px(36.))
            .h(px(36.))
            .rounded_md()
            .cursor_pointer()
            .flex()
            .items_center()
            .justify_center()
            .bg(if active { rgb(0x26303c) } else { rgb(0x12161d) })
            .hover(|style| style.bg(rgb(0x202833)))
            .child(Self::icon_image(icon, 20.))
            .on_click(on_click)
            .into_any_element()
    }

    fn window_button(
        id: &'static str,
        icon: Icon,
        area: WindowControlArea,
        on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
    ) -> gpui::AnyElement {
        div()
            .id(id)
            .w(px(36.))
            .h(px(36.))
            .window_control_area(area)
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(|style| style.bg(rgb(0x202833)))
            .child(Self::icon_image(icon, 16.))
            .on_click(on_click)
            .into_any_element()
    }

    fn icon_image(icon: Icon, size_px: f32) -> gpui::AnyElement {
        // Keep icons centralized and themeable. The actual SVG files stay editable in
        // `assets/icons/*.svg`, while the code only depends on logical icon names.
        svg()
            .path(icon.asset_path())
            .w(px(size_px))
            .h(px(size_px))
            .text_color(rgb(0xede8dd))
            .into_any_element()
    }

    fn render_window_header(&self, _cx: &mut Context<Self>) -> gpui::AnyElement {
        // Keep the draggable zone isolated from the system buttons; mixing them caused
        // click handling glitches on some platforms.
        div()
            .id("window-header")
            .w_full()
            .h(px(36.))
            .px_3()
            .bg(rgb(0x0f1319))
            .border_b_1()
            .border_color(rgb(0x202833))
            .flex()
            .items_center()
            .child(
                div()
                    .id("window-drag-area")
                    .flex_1()
                    .h_full()
                    .flex()
                    .items_center()
                    .window_control_area(WindowControlArea::Drag)
                    .on_mouse_down(MouseButton::Left, move |event, window, _| {
                        if event.click_count != 2 {
                            window.start_window_move();
                        }
                    })
                    .on_click(|event, window, _| {
                        if event.click_count() == 2 {
                            window.zoom_window();
                        }
                    })
                    .child(
                        div()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(rgb(0xede8dd))
                            .child("Tape"),
                    ),
            )
            .when(cfg!(not(target_os = "macos")), |this| {
                this.child(
                    div()
                        .flex_none()
                        .h_full()
                        .flex()
                        .items_center()
                        .child(Self::window_button(
                            "window-minimize",
                            Icon::WindowMinimize,
                            WindowControlArea::Min,
                            |_, window, _| window.minimize_window(),
                        ))
                        .child(Self::window_button(
                            "window-maximize",
                            Icon::WindowMaximize,
                            WindowControlArea::Max,
                            |_, window, _| window.zoom_window(),
                        ))
                        .child(Self::window_button(
                            "window-close",
                            Icon::WindowClose,
                            WindowControlArea::Close,
                            |_, window, _| window.remove_window(),
                        )),
                )
            })
            .into_any_element()
    }

    fn render_top_panel(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let Some(title) = self.current_track_title() else {
            return div().into_any_element();
        };

        let artist = self
            .current_track_artist()
            .unwrap_or_else(|| SharedString::from(""));

        let progress = self.progress_ratio();

        let duration_ms = self.view_model.player.duration_ms;

        let play_icon = match self.view_model.player.status {
            PlaybackStatus::Playing => Icon::PlayerPause,
            PlaybackStatus::Paused | PlaybackStatus::Stopped => Icon::PlayerPlay,
        };

        // TODO(ui-maint): move layout constants and colors into a dedicated theme/style module.
        div()
            .w_full()
            .h(px(56.))
            .px_3()
            .mb_2()
            .bg(rgb(0x0f1319))
            .border_b_1()
            .border_color(rgb(0x202833))
            .flex()
            .items_center()
            .gap_3()
            .child(match &self.view_model.player.artwork_path {
                Some(path) => div()
                    .w(px(56.))
                    .h_full()
                    .flex_none()
                    .overflow_hidden()
                    .rounded_md()
                    .child(
                        img(path.clone())
                            .size_full()
                            .object_fit(ObjectFit::Cover)
                            .with_fallback(|| {
                                div()
                                    .size_full()
                                    .bg(rgb(0x49566c))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_color(rgb(0xe7e2d7))
                                    .child("♪")
                                    .into_any_element()
                            }),
                    ),
                None => div()
                    .w(px(56.))
                    .h_full()
                    .flex_none()
                    .bg(rgb(0x49566c))
                    .rounded_md()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(rgb(0xe7e2d7))
                    .child("♪"),
            })
            .child(
                div()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .flex_initial()
                    .flex_basis(px(320.))
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .justify_center()
                    .child(
                        div()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .truncate()
                            .child(title),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(rgb(0xc2b7a1))
                            .truncate()
                            .child(artist),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .gap_2()
                    .child(Self::icon_button(
                        "previous-track",
                        Icon::PlayerPrevious,
                        false,
                        cx.listener(|this, _, _, cx| {
                            this.restart_current_track();
                            cx.notify();
                        }),
                    ))
                    .child(Self::icon_button(
                        "play-pause",
                        play_icon,
                        matches!(self.view_model.player.status, PlaybackStatus::Playing),
                        cx.listener(|this, _, _, cx| {
                            this.toggle_playback();
                            cx.notify();
                        }),
                    ))
                    .child(Self::icon_button(
                        "next-track",
                        Icon::PlayerNext,
                        false,
                        cx.listener(|this, _, _, cx| {
                            this.skip_forward();
                            cx.notify();
                        }),
                    )),
            )
            .child(
                div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .justify_center()
                    .child(self.render_progress_bar(duration_ms, progress, cx))
                    .child(div().text_xs().text_color(rgb(0xb9b39f)).child(format!(
                            "{} / {}",
                            format_millis(self.progress_display_position_ms()),
                            duration_ms
                                .map(format_millis)
                                .unwrap_or_else(|| "--:--".to_owned())
                        ))),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .gap_2()
                    .child(Self::icon_button(
                        "shuffle-toggle",
                        Icon::PlayerShuffle,
                        self.shuffle_enabled,
                        cx.listener(|this, _, _, cx| {
                            this.shuffle_enabled = !this.shuffle_enabled;
                            cx.notify();
                        }),
                    ))
                    .child(Self::icon_button(
                        "repeat-toggle",
                        Icon::PlayerRepeat,
                        self.repeat_enabled,
                        cx.listener(|this, _, _, cx| {
                            this.repeat_enabled = !this.repeat_enabled;
                            cx.notify();
                        }),
                    ))
                    .child(Self::icon_button(
                        "queue-toggle",
                        Icon::PanelTracklist,
                        self.is_tracklist_panel_open,
                        cx.listener(|this, _, _, cx| {
                            this.is_tracklist_panel_open = !this.is_tracklist_panel_open;
                            cx.notify();
                        }),
                    )),
            )
            .into_any_element()
    }

    fn render_progress_bar(
        &self,
        duration_ms: Option<u64>,
        progress: f32,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let Some(_duration_ms) = duration_ms.filter(|duration_ms| *duration_ms > 0) else {
            return div()
                .w_full()
                .h(px(8.))
                .bg(rgb(0x202833))
                .rounded_lg()
                .into_any_element();
        };

        let entity = cx.entity();
        div()
            .id("progress-bar")
            .relative()
            .w_full()
            .h(px(8.))
            .bg(rgb(0x202833))
            .rounded_lg()
            .cursor_pointer()
            .overflow_hidden()
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .h_full()
                    .w(relative(progress.clamp(0.0, 1.0)))
                    .bg(rgb(0xa6583b)),
            )
            .child(
                canvas(
                    {
                        let entity = entity.clone();
                        move |bounds, _window, cx| {
                            entity.update(cx, |this, _| {
                                this.progress_bar_bounds = Some(bounds);
                            });
                        }
                    },
                    |_bounds, _, _window, _cx| {},
                )
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .bottom_0(),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, _, cx| {
                    this.start_progress_drag(event.position);
                    cx.notify();
                }),
            )
            .into_any_element()
    }

    fn render_content_header(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        div()
            .w_full()
            .h(px(36.))
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(Self::icon_button(
                        "toggle-tags",
                        Icon::PanelTags,
                        self.is_filter_panel_open,
                        cx.listener(|this, _, _, cx| {
                            this.is_filter_panel_open = !this.is_filter_panel_open;
                            cx.notify();
                        }),
                    ))
                    .children(
                        // TODO(ui-maint): `group_by` is still mostly presentational. Once album
                        // and artist views exist, route this through typed view models instead of
                        // keeping display-specific branching in the root view.
                        [
                            LibraryGroupBy::Track,
                            LibraryGroupBy::Album,
                            LibraryGroupBy::Artist,
                        ]
                        .into_iter()
                        .enumerate()
                        .map(|(index, group_by)| {
                            let is_selected = self.view_model.group_by == group_by;
                            div()
                                .id(("group-by", index))
                                .cursor_pointer()
                                .text_color(if is_selected {
                                    rgb(0xede8dd)
                                } else {
                                    rgb(0xb2a892)
                                })
                                .font_weight(if is_selected {
                                    gpui::FontWeight::SEMIBOLD
                                } else {
                                    gpui::FontWeight::NORMAL
                                })
                                .child(group_by.label())
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if let Err(error) = this.app_shell.set_group_by(group_by) {
                                        this.local_error = Some(error.message);
                                    }
                                    cx.notify();
                                }))
                        }),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .when(!self.view_model.search_query.is_empty(), |this| {
                        this.child(
                            div()
                                .px_2()
                                .py_1()
                                .bg(rgb(0x202833))
                                .rounded_md()
                                .text_sm()
                                .child(format!("\"{}\"", self.view_model.search_query)),
                        )
                    })
                    .when(!self.view_model.search_query.is_empty(), |this| {
                        this.child(Self::header_button(
                            "clear-search",
                            "Clear",
                            false,
                            cx.listener(|this, _, _, cx| {
                                this.search_query.clear();
                                this.search_draft.clear();
                                if let Err(error) = this.app_shell.clear_search() {
                                    this.local_error = Some(error.message);
                                }
                                cx.notify();
                            }),
                        ))
                    })
                    .child(Self::icon_button(
                        "open-search",
                        Icon::PanelSearch,
                        self.is_search_modal_open,
                        cx.listener(|this, _, _, cx| {
                            this.open_search_modal();
                            cx.notify();
                        }),
                    )),
            )
            .into_any_element()
    }

    fn render_sort_header(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        div()
            .w_full()
            .h(px(28.))
            .flex()
            .items_center()
            .text_sm()
            .text_color(rgb(0xc2b7a1))
            .children(
                [
                    (TrackSortAttribute::Title, 0.38_f32),
                    (TrackSortAttribute::Album, 0.28_f32),
                    (TrackSortAttribute::Artist, 0.24_f32),
                ]
                .into_iter()
                .enumerate()
                .map(|(index, (attribute, basis))| {
                    let suffix = if self.view_model.sort_attribute == attribute {
                        if self.view_model.sort_ascending {
                            " ↑"
                        } else {
                            " ↓"
                        }
                    } else {
                        ""
                    };

                    div()
                        .id(("sort", index))
                        .flex_grow()
                        .flex_basis(relative(basis))
                        .truncate()
                        .text_left()
                        .cursor_pointer()
                        .child(format!("{}{}", attribute.label(), suffix))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.update_sort(attribute);
                            cx.notify();
                        }))
                }),
            )
            .child(
                div()
                    .id(("sort", 999usize))
                    .w(px(88.))
                    .flex_none()
                    .truncate()
                    .text_left()
                    .cursor_pointer()
                    .child(format!(
                        "Duration{}",
                        if self.view_model.sort_attribute == TrackSortAttribute::Duration {
                            if self.view_model.sort_ascending {
                                " ↑"
                            } else {
                                " ↓"
                            }
                        } else {
                            ""
                        }
                    ))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.update_sort(TrackSortAttribute::Duration);
                        cx.notify();
                    })),
            )
            .into_any_element()
    }

    fn render_track_row(
        &self,
        index: usize,
        track: &TrackRowViewModel,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let is_selected = track.is_selected;
        let is_current = track.is_current;

        let bg = if is_selected {
            rgb(0x394657)
        } else if is_current {
            rgb(0x293340)
        } else {
            rgb(0x161b23)
        };

        let track_id = track.id.clone();
        div()
            .id(("track-row", index))
            .w_full()
            .min_h(px(32.))
            .px_3()
            .py_2()
            .bg(bg)
            .hover(|style| style.bg(rgb(0x24303d)))
            .rounded_md()
            .cursor_pointer()
            .flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .flex_grow()
                    .flex_basis(relative(0.38))
                    .truncate()
                    .text_left()
                    .font_weight(if is_current {
                        gpui::FontWeight::SEMIBOLD
                    } else {
                        gpui::FontWeight::NORMAL
                    })
                    .child(track.title.clone()),
            )
            .child(
                div()
                    .flex_grow()
                    .flex_basis(relative(0.28))
                    .truncate()
                    .text_left()
                    .child(track.album.clone()),
            )
            .child(
                div()
                    .flex_grow()
                    .flex_basis(relative(0.24))
                    .truncate()
                    .text_left()
                    .child(track.artist.clone()),
            )
            .child(
                div()
                    .w(px(88.))
                    .flex_none()
                    .truncate()
                    .text_left()
                    .child(track.duration_label.clone()),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.play_track_by_id(track_id.clone());
                cx.notify();
            }))
            .into_any_element()
    }

    fn render_track_list(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        if self.view_model.tracks.is_empty() {
            return div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .text_color(rgb(0xb2a892))
                .child("Import music with `tape-catalog-cli import <path>`.")
                .into_any_element();
        }

        div()
            .flex_1()
            .flex()
            .flex_col()
            .gap_2()
            .overflow_hidden()
            .child(
                div()
                    .text_sm()
                    .text_color(rgb(0xb2a892))
                    .child(format!("{} tracks", self.view_model.track_count())),
            )
            .child(self.render_sort_header(cx))
            .child(
                div()
                    .id("track-scroll")
                    .flex_1()
                    .h_full()
                    .overflow_y_scroll()
                    // TODO(ui-maint): virtualize this list before pointing it at large libraries.
                    .child(
                        div().w_full().flex().flex_col().gap_1().children(
                            self.view_model
                                .tracks
                                .iter()
                                .enumerate()
                                .map(|(index, track)| self.render_track_row(index, track, cx)),
                        ),
                    ),
            )
            .into_any_element()
    }

    fn render_filter_panel(&self) -> gpui::AnyElement {
        div()
            .w(px(320.))
            .h_full()
            .flex_none()
            .flex_shrink_0()
            .px_3()
            .py_3()
            .bg(rgb(0x141920))
            .border_r_1()
            .border_color(rgb(0x202833))
            .flex()
            .flex_col()
            .gap_2()
            .child(div().font_weight(gpui::FontWeight::SEMIBOLD).child("Tags"))
            .child(
                div()
                    .text_color(rgb(0xb2a892))
                    .child("Tag filters will appear here."),
            )
            .into_any_element()
    }

    fn render_tracklist_panel(&self) -> gpui::AnyElement {
        div()
            .w(px(320.))
            .h_full()
            .flex_none()
            .flex_shrink_0()
            .px_3()
            .py_3()
            .bg(rgb(0x141920))
            .border_l_1()
            .border_color(rgb(0x202833))
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child("Tracklist"),
            )
            .child(
                div()
                    .text_color(rgb(0xb2a892))
                    .child("The queue is still empty for now."),
            )
            .into_any_element()
    }

    fn render_search_modal(&self) -> gpui::AnyElement {
        if !self.is_search_modal_open {
            return div().into_any_element();
        }

        div()
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .bottom_0()
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .bg(rgba(0x00000099)),
            )
            .child(
                div()
                    .size_full()
                    .flex()
                    .justify_center()
                    .items_center()
                    .child(
                        div()
                            .w(px(420.))
                            .px_4()
                            .py_4()
                            .bg(rgb(0x151b23))
                            .border_1()
                            .border_color(rgb(0x304055))
                            .rounded_xl()
                            .shadow_lg()
                            .flex()
                            .flex_col()
                            .gap_3()
                            .child(
                                div()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .child("Search"),
                            )
                            .child(
                                div()
                                    .w_full()
                                    .min_h(px(40.))
                                    .px_3()
                                    .py_2()
                                    .bg(rgb(0x0e131a))
                                    .border_1()
                                    .border_color(rgb(0x465a75))
                                    .rounded_md()
                                    .child(if self.search_draft.is_empty() {
                                        SharedString::from("Type to search title, album or artist")
                                    } else {
                                        SharedString::from(format!("{}|", self.search_draft))
                                    }),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(rgb(0xb2a892))
                                    .child("Enter applies. Escape closes."),
                            ),
                    ),
            )
            .into_any_element()
    }
}

impl Focusable for TapeRoot {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for TapeRoot {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // TODO(ui-maint): the root view still mixes command dispatch, transient UI state and
        // service-backed state. Push more of this into `tape-app` as view models/commands.
        div()
            .id("tape-root")
            .key_context(if self.is_search_modal_open {
                "TapeSearch"
            } else {
                "Tape"
            })
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(Self::toggle_filters_action))
            .on_action(cx.listener(Self::toggle_tracklist_action))
            .on_action(cx.listener(Self::open_search_action))
            .on_action(cx.listener(Self::toggle_playback_action))
            .on_action(cx.listener(Self::clear_search_action))
            .on_key_down(cx.listener(Self::handle_key_down))
            .on_mouse_move(cx.listener(Self::handle_global_mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::handle_global_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::handle_global_mouse_up))
            .size_full()
            .bg(rgb(0x12161d))
            .text_color(rgb(0xede8dd))
            .relative()
            .child(
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .child(self.render_window_header(cx))
                    .child(
                        div()
                            .flex_1()
                            .flex_basis(relative(0.))
                            .overflow_hidden()
                            .p_3()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .when(self.view_model.player.has_track(), |this| {
                                this.child(self.render_top_panel(cx))
                            })
                            .child(
                                div()
                                    .flex_1()
                                    .flex()
                                    .overflow_hidden()
                                    .when(self.is_filter_panel_open, |this| {
                                        this.child(self.render_filter_panel())
                                    })
                                    .child(
                                        div()
                                            .flex_1()
                                            .flex_basis(relative(0.))
                                            .overflow_hidden()
                                            .flex()
                                            .flex_col()
                                            .gap_3()
                                            .child(self.render_content_header(cx))
                                            .when_some(
                                                self.local_error
                                                    .clone()
                                                    .or_else(|| self.view_model.last_error.clone()),
                                                |this, error| {
                                                    this.child(
                                                        div()
                                                            .text_sm()
                                                            .text_color(rgb(0xe67b6f))
                                                            .child(error),
                                                    )
                                                },
                                            )
                                            .child(self.render_track_list(cx)),
                                    )
                                    .when(self.is_tracklist_panel_open, |this| {
                                        this.child(self.render_tracklist_panel())
                                    }),
                            ),
                    ),
            )
            .child(self.render_search_modal())
    }
}

fn format_millis(value_ms: u64) -> String {
    format_seconds(value_ms / 1_000)
}

fn format_seconds(value_seconds: u64) -> String {
    let minutes = value_seconds / 60;
    let seconds = value_seconds % 60;
    format!("{minutes:02}:{seconds:02}")
}
