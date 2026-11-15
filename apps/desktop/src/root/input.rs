//! Keyboard, action and global mouse handlers of the root view.

use gpui::{Context, KeyDownEvent, MouseButton, MouseMoveEvent, MouseUpEvent, Window};
use tape_app::TapeMode;

use super::{LibrarySetupModal, ProgressInteractionState, TapeRoot};
use crate::{ClearSearch, OpenSearch, ToggleFilters, TogglePlayback, ToggleTracklist};

impl TapeRoot {
    pub(crate) fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.tag_editor.is_some() {
            if event.keystroke.key.as_str() == "escape" {
                self.tag_editor = None;
                cx.notify();
            }
            return;
        }
        // Their keys come from their own actions, and text from the focused
        // input's handler: the root must not eat them.
        if self.metadata_editor.is_some() || self.library_care.is_some() {
            return;
        }
        if let Some(request_id) = self.tracklist_view.replacement {
            if event.keystroke.key.as_str() == "escape" {
                self.dispatch(tape_app::AppCommand::Playback(
                    tape_app::PlaybackCommand::ConfirmTracklistReplacement {
                        request_id,
                        replace: false,
                    },
                ));
                cx.notify();
            }
            cx.stop_propagation();
            return;
        }

        // Escape closes the menus.
        if event.keystroke.key.as_str() == "escape"
            && (self.track_context_menu.is_some()
                || self.track_tag_menu.is_some()
                || self.tag_context_menu.is_some())
        {
            self.track_context_menu = None;
            self.track_tag_menu = None;
            self.tag_context_menu = None;
            cx.stop_propagation();
            cx.notify();
            return;
        }

        // Destructive: Escape cancels, nothing confirms from the keyboard.
        // Other keys are swallowed so that Space does not toggle playback.
        // The downloads' modals likewise.
        if self.removal_modal.is_some() || self.no_space.is_some() || self.is_downloads_modal_open {
            if event.keystroke.key.as_str() == "escape" {
                self.removal_modal = None;
                self.no_space = None;
                self.close_downloads_modal();
                cx.notify();
            }
            cx.stop_propagation();
            return;
        }

        // Escape clears the track selection.
        if event.keystroke.key.as_str() == "escape" && !self.selected_tracks.is_empty() {
            self.selected_tracks.clear();
            self.selection_anchor = None;
            cx.stop_propagation();
            cx.notify();
            return;
        }

        // TODO(ui-maint): replace this manual text editing with a proper GPUI text input once
        // we need selection, IME, clipboard and richer search interactions.
        if self.is_settings_modal_open || self.is_library_info_modal_open {
            if event.keystroke.key.as_str() == "escape" {
                self.close_settings_modal();
                self.close_library_info_modal();
                cx.stop_propagation();
                cx.notify();
            }
            return;
        }

        if self.new_tag_modal.is_some() {
            let key = event.keystroke.key.as_str();
            match key {
                "escape" => {
                    self.close_new_tag_modal();
                    cx.stop_propagation();
                    cx.notify();
                }
                "enter" => {
                    self.apply_new_tag();
                    cx.stop_propagation();
                    cx.notify();
                }
                "backspace" => {
                    self.new_tag_draft.pop();
                    cx.stop_propagation();
                    cx.notify();
                }
                _ => {
                    let modifiers = event.keystroke.modifiers;
                    let allows_text = !modifiers.control
                        && !modifiers.alt
                        && !modifiers.platform
                        && !modifiers.function;

                    if allows_text
                        && let Some(text) = &event.keystroke.key_char
                        && !text.chars().any(char::is_control)
                    {
                        self.new_tag_draft.push_str(text);
                        cx.stop_propagation();
                        cx.notify();
                    }
                }
            }
            return;
        }

        if self.library_setup_modal.is_some() {
            let consumed = match self.library_setup_modal {
                Some(LibrarySetupModal::CreateLibrary) => {
                    self.handle_create_library_key_down(event)
                }
                Some(LibrarySetupModal::JoinLibrary) => self.handle_join_library_key_down(event),
                Some(LibrarySetupModal::ImportMusic)
                    if event.keystroke.key.as_str() == "escape" =>
                {
                    self.close_library_setup_modal();
                    true
                }
                Some(LibrarySetupModal::ImportMusic) | None => false,
            };

            if consumed {
                cx.stop_propagation();
                cx.notify();
            }
            return;
        }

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
                // While the answer to the text typed last is on its way, the
                // rows shown are those of an older text: Enter waits for it
                // rather than open what the user did not search for.
                let answered = self.search_results.query == self.search_draft;
                if let Some(row) = self.search_selected.filter(|_| answered) {
                    self.activate_search_row(row);
                }
                cx.stop_propagation();
                cx.notify();
            }
            "up" | "down" => {
                self.move_search_selection(key == "down");
                cx.stop_propagation();
                cx.notify();
            }
            "backspace" => {
                if self.search_draft.pop().is_some() {
                    self.search_draft_changed();
                }
                cx.stop_propagation();
                cx.notify();
            }
            _ => {
                let modifiers = event.keystroke.modifiers;
                let allows_text = !modifiers.control
                    && !modifiers.alt
                    && !modifiers.platform
                    && !modifiers.function;

                if allows_text
                    && let Some(text) = &event.keystroke.key_char
                    && !text.chars().any(char::is_control)
                {
                    self.search_draft.push_str(text);
                    self.search_draft_changed();
                    cx.stop_propagation();
                    cx.notify();
                }
            }
        }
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
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.app_mode != TapeMode::App {
            return;
        }
        self.open_search_modal();
        cx.notify();
    }

    pub(crate) fn clear_search_action(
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

    pub(crate) fn handle_global_mouse_up(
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
}
