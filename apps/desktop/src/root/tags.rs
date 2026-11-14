//! Tags and the menus and modals around them: new tag, track tag menu, tag filter, closing all overlays.

use gpui::Pixels;
use tape_app::{AppCommand, CatalogCommand, TagCommand};
use tape_core::{TagId, TrackId};

use super::{NewTagContext, TapeRoot, TrackTagMenuContext};

impl TapeRoot {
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
