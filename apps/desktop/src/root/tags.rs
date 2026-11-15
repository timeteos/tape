//! Tags and the menus and modals around them: new tag, track tag menu, tag filter, the
//! header that edits the selected tag, closing all overlays.

use gpui::Pixels;
use tape_app::{AppCommand, CatalogCommand, TagCommand};
use tape_core::{TagId, TrackId};

use super::{NewTagContext, TapeRoot, TrackTagMenuContext};

use crate::components::text_input::{Edited, TextInput};
use crate::theme::theme;
use crate::{CancelEdit, SaveEdit};
use gpui::{AppContext, Context, Entity, Focusable, Subscription, Window};

pub(crate) const DESCRIPTION_LIMIT: usize = 240;

/// The description as the app stores it: whitespace collapsed.
pub(crate) fn collapsed(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The inputs of the header of the one selected tag. The values are what the
/// inputs were last set to or saved as: a tag that differs from them changed
/// elsewhere.
pub(crate) struct TagHeader {
    pub(crate) tag_id: TagId,
    pub(crate) name: Entity<TextInput>,
    pub(crate) description: Entity<TextInput>,
    name_value: String,
    description_value: Option<String>,
    _subscriptions: Vec<Subscription>,
}

impl TapeRoot {
    /// Keeps `tag_header` for the one selected tag: new inputs when the tag
    /// changes, none otherwise; the text follows the tag unless being edited.
    pub(crate) fn sync_tag_header(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let tag = self
            .tags_view
            .selected_tags
            .as_ref()
            .filter(|selected| selected.len() == 1)
            .and_then(|selected| self.tags_view.tags.iter().find(|tag| tag.id == selected[0]))
            .cloned();
        // Another tag, or none: what is being typed in the old header is kept.
        if self
            .tag_header
            .as_ref()
            .is_some_and(|h| tag.as_ref().is_none_or(|tag| tag.id != h.tag_id))
        {
            self.commit_tag_name(cx);
            self.commit_tag_description(cx);
            self.tag_header = None;
        }
        let Some(tag) = tag else {
            return;
        };
        if self.tag_header.is_none() {
            let t = theme();
            let name = cx.new(|cx| {
                TextInput::new(tag.name.clone(), cx).bare(
                    20.,
                    t.text_primary,
                    gpui::FontWeight::SEMIBOLD,
                )
            });
            let description = cx.new(|cx| {
                let mut input = TextInput::new(tag.description.clone().unwrap_or_default(), cx)
                    .bare(14., t.text_secondary, gpui::FontWeight::NORMAL);
                input.set_placeholder("Add a description");
                input
            });
            let name_focus = name.read(cx).focus_handle(cx);
            let description_focus = description.read(cx).focus_handle(cx);
            let subscriptions = vec![
                // The counter follows the text.
                cx.subscribe(&description, |_, _, _: &Edited, cx| cx.notify()),
                cx.on_focus_out(&name_focus, window, |this, _, _, cx| {
                    this.commit_tag_name(cx);
                }),
                cx.on_focus_out(&description_focus, window, |this, _, _, cx| {
                    this.commit_tag_description(cx);
                    cx.notify();
                }),
                // The counter shows while focused.
                cx.on_focus_in(&description_focus, window, |_, _, cx| cx.notify()),
            ];
            self.tag_header = Some(TagHeader {
                tag_id: tag.id.clone(),
                name,
                description,
                name_value: tag.name.clone(),
                description_value: tag.description.clone(),
                _subscriptions: subscriptions,
            });
        }
        let Some(header) = self.tag_header.as_mut() else {
            return;
        };
        if header.name_value != tag.name
            && !header.name.read(cx).focus_handle(cx).is_focused(window)
        {
            header
                .name
                .update(cx, |input, cx| input.set_text(tag.name.clone(), cx));
            header.name_value = tag.name;
        }
        if header.description_value != tag.description
            && !header
                .description
                .read(cx)
                .focus_handle(cx)
                .is_focused(window)
        {
            header.description.update(cx, |input, cx| {
                input.set_text(tag.description.clone().unwrap_or_default(), cx)
            });
            header.description_value = tag.description;
        }
    }

    /// Saves the name, or puts the saved one back when empty or unchanged.
    fn commit_tag_name(&mut self, cx: &mut Context<Self>) {
        let Some(header) = self.tag_header.as_mut() else {
            return;
        };
        let name = header.name.read(cx).text().trim().to_owned();
        if name.is_empty() || name == header.name_value {
            let value = header.name_value.clone();
            header
                .name
                .update(cx, |input, cx| input.set_text(value, cx));
            return;
        }
        let tag_id = header.tag_id.clone();
        header.name_value = name.clone();
        self.dispatch(AppCommand::Tags(TagCommand::RenameTag { tag_id, name }));
    }

    /// Saves the description, or puts the saved one back when over the limit
    /// or unchanged.
    fn commit_tag_description(&mut self, cx: &mut Context<Self>) {
        let Some(header) = self.tag_header.as_mut() else {
            return;
        };
        let text = collapsed(header.description.read(cx).text());
        let description = (!text.is_empty()).then_some(text);
        let length = description.as_ref().map_or(0, |text| text.chars().count());
        if length > DESCRIPTION_LIMIT || description == header.description_value {
            let value = header.description_value.clone().unwrap_or_default();
            header
                .description
                .update(cx, |input, cx| input.set_text(value, cx));
            return;
        }
        let tag_id = header.tag_id.clone();
        header.description_value = description.clone();
        self.dispatch(AppCommand::Tags(TagCommand::SetDescription {
            tag_id,
            description,
        }));
    }

    /// Enter in the header: leaving the input saves it, unless the
    /// description is too long, which stays to be shortened.
    pub(crate) fn save_tag_header(
        &mut self,
        _: &SaveEdit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let too_long = self.tag_header.as_ref().is_some_and(|header| {
            collapsed(header.description.read(cx).text())
                .chars()
                .count()
                > DESCRIPTION_LIMIT
        });
        if !too_long {
            self.focus_handle.focus(window, cx);
        }
    }

    /// Escape in the header: puts the saved texts back and leaves.
    pub(crate) fn cancel_tag_header(
        &mut self,
        _: &CancelEdit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(header) = &self.tag_header {
            let name = header.name_value.clone();
            let description = header.description_value.clone().unwrap_or_default();
            header.name.update(cx, |input, cx| input.set_text(name, cx));
            header
                .description
                .update(cx, |input, cx| input.set_text(description, cx));
        }
        self.focus_handle.focus(window, cx);
    }

    pub(crate) fn open_new_tag_modal(&mut self, track_id: Option<TrackId>) {
        self.new_tag_modal = Some(NewTagContext { track_id });
        self.new_tag_draft.clear();
        self.is_search_modal_open = false;
        self.is_settings_modal_open = false;
        self.close_library_info_modal();
    }

    pub(crate) fn close_new_tag_modal(&mut self) {
        self.new_tag_modal = None;
        self.new_tag_draft.clear();
    }

    /// Before another modal opens.
    pub(crate) fn close_menus_and_modals(&mut self) {
        self.close_new_tag_modal();
        self.close_search_modal();
        self.is_settings_modal_open = false;
        self.close_library_info_modal();
        self.close_downloads_modal();
        self.removal_modal = None;
        self.metadata_editor = None;
        self.library_care = None;
        self.no_space = None;
        self.track_tag_menu = None;
        self.track_context_menu = None;
        self.tag_context_menu = None;
    }

    pub(crate) fn open_track_tag_menu(
        &mut self,
        track_id: TrackId,
        track_title: String,
        position: gpui::Point<Pixels>,
    ) {
        self.dispatch(AppCommand::Tags(TagCommand::LoadTrackTags(
            track_id.clone(),
        )));
        self.track_tag_menu = Some(TrackTagMenuContext {
            track_id,
            track_title,
            position,
        });
    }

    pub(crate) fn close_track_tag_menu(&mut self) {
        self.track_tag_menu = None;
    }

    pub(crate) fn toggle_track_tag_from_menu(&mut self, tag_id: TagId) {
        // The checks follow the tags the app republishes.
        let Some(track_id) = self.track_tag_menu.as_ref().map(|m| m.track_id.clone()) else {
            return;
        };
        self.dispatch(AppCommand::Tags(TagCommand::ToggleTrackTag {
            track_id,
            tag_id,
        }));
    }

    pub(crate) fn apply_new_tag(&mut self) {
        let name = self.new_tag_draft.trim().to_owned();
        if name.is_empty() {
            self.local_error = Some("Tag name cannot be empty.".to_owned());
            return;
        }

        let track_id = self
            .new_tag_modal
            .as_ref()
            .and_then(|context| context.track_id.clone());
        let command = if let Some(track_id) = track_id {
            AppCommand::Tags(TagCommand::CreateTag {
                name,
                track_id: Some(track_id),
            })
        } else {
            AppCommand::Tags(TagCommand::CreateTag {
                name,
                track_id: None,
            })
        };
        self.dispatch(command);
        self.close_new_tag_modal();
    }

    pub(crate) fn set_tag_filter(
        &mut self,
        selected_tags: Option<std::collections::HashSet<tape_core::TagId>>,
    ) {
        // The selection is owned by the core and comes back through
        // `tags_view.selected_tags` with the filtered catalog. Mirror it
        // optimistically so a quick second click builds on this one.
        self.tags_view.selected_tags = selected_tags
            .as_ref()
            .map(|tags| tags.iter().cloned().collect());
        self.dispatch(AppCommand::Catalog(CatalogCommand::SetTagFilter {
            tag_ids: selected_tags.map(|tags| tags.into_iter().collect()),
        }));
    }
}
