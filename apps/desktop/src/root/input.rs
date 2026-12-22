//! Keyboard, action and global mouse handlers of the root view.

use gpui::{Context, KeyDownEvent, MouseButton, MouseMoveEvent, MouseUpEvent, Window};
use tape_app::{DeviceSettingsChange, TapeMode};

use super::overlays::{LibraryOnboarding, Overlay};
use super::{ProgressInteractionState, Surface, TapeRoot};
use crate::components::library_onboarding_modal::pairing_code;
use crate::components::settings_modal::SettingsPage;
use crate::{OpenSearch, ToggleFilters, TogglePlayback, ToggleTracklist};

impl TapeRoot {
    /// Enter, Up and Down in the overlays whose input does not use them, and
    /// the keys of a duel.
    /// Their text comes from the focused input.
    pub(crate) fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = event.keystroke.key.as_str();
        if key == "escape" && self.cancel_tracklist_drag(cx) {
            cx.stop_propagation();
            return;
        }
        let duel = matches!(
            self.overlays.last(),
            Some(Overlay::Settings(SettingsPage::Ranking))
        ) && !event.keystroke.modifiers.modified()
            // A held key would decide the next duels unseen.
            && !event.is_held;
        if duel && self.duel_key(key) {
            cx.stop_propagation();
            self.surfaces.notify(Surface::Overlay, cx);
            return;
        }
        match (key, self.overlays.last()) {
            ("enter", Some(Overlay::Search(_))) => self.activate_selected_search_row(window, cx),
            ("up" | "down", Some(Overlay::Search(_))) => {
                self.move_search_selection(key == "down", cx);
            }
            ("enter", Some(Overlay::NewTag(_))) => self.apply_new_tag(window, cx),
            ("enter", Some(Overlay::LibraryOnboarding(LibraryOnboarding::Create(input)))) => {
                let name = input.read(cx).text().to_owned();
                self.submit_create_library(&name);
            }
            ("enter", Some(Overlay::LibraryOnboarding(LibraryOnboarding::Join { inputs, .. }))) => {
                let code = pairing_code(inputs, cx);
                self.submit_join_library(code);
            }
            ("enter", Some(Overlay::Share(_))) => self.submit_share_code(window, cx),
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }

    pub(crate) fn toggle_filters_action(
        &mut self,
        _: &ToggleFilters,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.app_mode != TapeMode::App {
            return;
        }
        self.is_filter_panel_open = !self.is_filter_panel_open;
        cx.notify();
    }

    pub(crate) fn toggle_tracklist_action(
        &mut self,
        _: &ToggleTracklist,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.app_mode != TapeMode::App {
            return;
        }
        self.toggle_tracklist_panel();
        cx.notify();
    }

    pub(crate) fn open_search_action(
        &mut self,
        _: &OpenSearch,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.app_mode != TapeMode::App {
            return;
        }
        self.open_search_modal(window, cx);
    }

    pub(crate) fn toggle_playback_action(
        &mut self,
        _: &TogglePlayback,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.app_mode != TapeMode::App {
            return;
        }
        self.toggle_playback();
        cx.notify();
    }

    pub(crate) fn handle_global_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.handle_tracklist_mouse_move(event, cx) {
            return;
        }
        // A drag draws its surface again, and the root, which lays the
        // surfaces out: a surface whose bounds change is drawn again too.
        if let Some((start_x, start_width)) = self.sidebar_resize
            && event.dragging()
        {
            self.sidebar_width = Some(start_width + event.position.x - start_x);
            self.surfaces.notify(Surface::Sidebar, cx);
            return;
        }
        if let Some((start_x, start_width)) = self.side_panel.resize
            && event.dragging()
        {
            self.side_panel.width = Some(start_width + start_x - event.position.x);
            self.surfaces.notify(Surface::Catalog, cx);
            return;
        }
        if event.dragging()
            && self
                .output_menu()
                .is_some_and(|menu| menu.dragging.is_some())
        {
            self.drag_output_volume(event.position);
            cx.notify();
            return;
        }
        if !matches!(
            self.progress_interaction,
            ProgressInteractionState::Dragging { .. }
        ) || !event.dragging()
        {
            return;
        }

        self.update_progress_drag(event.position);
        self.surfaces.notify(Surface::PlayerBar, cx);
    }

    pub(crate) fn handle_global_mouse_up(
        &mut self,
        event: &MouseUpEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.button != MouseButton::Left {
            return;
        }
        self.pressed_sidebar_request = None;
        self.finish_tracklist_drag(event.position, cx);

        // The sidebar keeps the dragged width, bounded, and saves it.
        if self.sidebar_resize.take().is_some() {
            let width = self.sidebar_width();
            self.sidebar_width = Some(width);
            self.update_settings(DeviceSettingsChange::SetSidebarWidth(
                width.as_f32().round() as u16,
            ));
            cx.notify();
        }

        if self.side_panel.resize.take().is_some() {
            let width = self.persisted_side_panel_width();
            self.side_panel.width = Some(width);
            self.update_settings(DeviceSettingsChange::SetSidePanelWidth(
                width.as_f32().round() as u16,
            ));
            cx.notify();
        }

        self.finish_output_volume();

        if matches!(
            self.progress_interaction,
            ProgressInteractionState::Dragging { .. }
        ) {
            self.finish_progress_drag(event.position);
            cx.notify();
        }
    }
}
