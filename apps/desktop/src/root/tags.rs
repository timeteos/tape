//! Tags and the menus and modals around them: new tag, track tag menu, tag filter, the
//! header that edits the selected tag.

use gpui::Pixels;
use tape_app::{
    AppCommand, CatalogCommand, NewTagContent, RequestType, StackId, TagCommand, TagSelection,
};
use tape_core::ops::MAX_TAG_NAME_CHARS;
use tape_core::{TagId, TrackId};

use super::overlays::{NewTag, Overlay};
use super::{Surface, TagPicker, TagTarget, TapeRoot};

use crate::components::text_input::{Edited, TextInput};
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
            .listed_tags()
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
            let name = cx.new(|cx| {
                TextInput::new(tag.name.clone(), cx)
                    .with_max_chars(MAX_TAG_NAME_CHARS)
                    .bare(24., |theme| theme.text_primary, gpui::FontWeight::SEMIBOLD)
            });
            let description = cx.new(|cx| {
                let mut input = TextInput::new(tag.description.clone().unwrap_or_default(), cx)
                    .bare(12., |theme| theme.text_faint, gpui::FontWeight::NORMAL);
                input.set_placeholder("Add a description");
                input
            });
            let name_focus = name.read(cx).focus_handle(cx);
            let description_focus = description.read(cx).focus_handle(cx);
            let subscriptions = vec![
                // The counter, in the catalog's header, follows the text.
                cx.subscribe(&description, |this, _, _: &Edited, cx| {
                    this.surfaces.notify(Surface::Catalog, cx);
                }),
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

    pub(crate) fn open_new_tag_modal(
        &mut self,
        track_id: Option<TrackId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input = cx.new(|cx| {
            let mut input = TextInput::new("", cx).with_max_chars(MAX_TAG_NAME_CHARS);
            input.set_placeholder("Tag name");
            input
        });
        self.open_overlay(Overlay::NewTag(NewTag { track_id, input }), window, cx);
    }

    /// Opens the tag picker for `target`.
    pub(crate) fn open_tag_picker(
        &mut self,
        target: TagTarget,
        position: gpui::Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let TagTarget::Track(track_id) = &target {
            self.dispatch(AppCommand::Tags(TagCommand::LoadTrackTags(
                track_id.clone(),
            )));
        }
        let menu = TagPicker { target, position };
        self.open_overlay(Overlay::TagPicker(menu), window, cx);
    }

    /// Whether the picker shows the tags of this track.
    pub(crate) fn tag_picker_on(&self, track_id: &TrackId) -> bool {
        self.tag_picker()
            .is_some_and(|picker| picker.target == TagTarget::Track(track_id.clone()))
    }

    /// A click on a tag of the picker: toggles it on the one track (the
    /// checks follow the tags the app republishes), or adds the tracks or the
    /// albums or artists to it and closes the picker.
    pub(crate) fn pick_tag(&mut self, tag_id: TagId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(target) = self.tag_picker().map(|picker| picker.target.clone()) else {
            return;
        };
        let (command, closes) = match target {
            TagTarget::Track(track_id) => (TagCommand::ToggleTrackTag { track_id, tag_id }, false),
            TagTarget::Tracks(track_ids) => {
                (TagCommand::AddTracksToTag { tag_id, track_ids }, true)
            }
            TagTarget::Collections(collections) => (collections.add_to_tag(tag_id), true),
        };
        self.dispatch(AppCommand::Tags(command));
        if closes {
            self.close_overlay(window, cx);
        }
        cx.notify();
    }

    pub(crate) fn apply_new_tag(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(new_tag) = self.new_tag() else {
            return;
        };
        let name = new_tag.input.read(cx).text().trim().to_owned();
        if name.is_empty() {
            self.local_error = Some("Tag name cannot be empty.".to_owned());
            return;
        }
        let with = new_tag.track_id.clone().map(NewTagContent::Track);
        self.dispatch(AppCommand::Tags(TagCommand::CreateTag { name, with }));
        self.close_overlay(window, cx);
    }

    /// Shows the tag selection, or Home once no tag is selected.
    pub(crate) fn set_tag_filter(&mut self, selected_tags: Option<TagSelection>) {
        let request = match selected_tags {
            Some(tags) => RequestType::TagView(tags),
            None => RequestType::Home,
        };
        self.show_catalog(request);
    }

    pub(crate) fn show_catalog(&mut self, request: RequestType) {
        self.uncover_listing();
        if self.dispatch(AppCommand::Catalog(CatalogCommand::Show(request.clone()))) {
            self.pending_request = Some(request);
        }
    }

    /// Before the listing changes: closes the detail if it is drawn over the
    /// listing, or will be (without the side panel, one may be opening).
    fn uncover_listing(&mut self) {
        if !self.settings.side_panel || self.is_side_panel_full_view() {
            self.dispatch(AppCommand::Catalog(CatalogCommand::CloseAll(
                StackId::Desktop,
            )));
        }
    }

    pub(crate) fn set_local_only(&mut self, local_only: bool) {
        self.uncover_listing();
        if self.dispatch(AppCommand::Catalog(CatalogCommand::SetLocalOnly(
            local_only,
        ))) {
            self.pending_local_only = Some(local_only);
        }
    }

    pub(crate) fn requested_view(&self) -> &RequestType {
        self.pending_request
            .as_ref()
            .unwrap_or(&self.tags_view.request)
    }

    pub(crate) fn requested_local_only(&self) -> bool {
        self.pending_local_only.unwrap_or(self.tags_view.local_only)
    }
}
