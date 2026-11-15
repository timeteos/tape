//! Tags and the menus and modals around them: new tag, track tag menu, tag filter, closing all overlays.

use gpui::Pixels;
use tape_app::{AppCommand, CatalogCommand, TagCommand};
use tape_core::{TagId, TrackId};

use super::{NewTagContext, TapeRoot, TrackTagMenuContext};

use crate::components::form::{primary_button, secondary_button};
use crate::components::modal::modal_layer;
use crate::components::text_input::{Edited, TextInput};
use crate::theme::theme;
use gpui::prelude::*;
use gpui::{Context, Entity, Subscription, Window, div, img, px};

pub(crate) struct TagEditor {
    original: tape_app::TagViewModel,
    name: Entity<TextInput>,
    description: Entity<TextInput>,
    image: Option<Option<std::path::PathBuf>>,
    _subscriptions: Vec<Subscription>,
}

impl TapeRoot {
    pub(crate) fn open_tag_editor(
        &mut self,
        tag: tape_app::TagViewModel,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_menus_and_modals();
        let name = cx.new(|cx| TextInput::new(tag.name.clone(), cx));
        let description =
            cx.new(|cx| TextInput::new(tag.description.clone().unwrap_or_default(), cx));
        let subscriptions = vec![
            cx.subscribe(&description, |_, _, _: &Edited, cx| cx.notify()),
            cx.subscribe(&name, |_, _, _: &Edited, cx| cx.notify()),
        ];
        use gpui::Focusable;
        name.read(cx).focus_handle(cx).focus(window, cx);
        self.tag_editor = Some(TagEditor {
            original: tag,
            name,
            description,
            image: None,
            _subscriptions: subscriptions,
        });
        cx.notify();
    }

    fn save_tag_editor(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.tag_editor.as_ref() else {
            return;
        };
        let name = editor.name.read(cx).text().trim().to_owned();
        let description = editor
            .description
            .read(cx)
            .text()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        if name.is_empty() || description.chars().count() > 240 {
            return;
        }
        let description = (!description.is_empty()).then_some(description);
        let id = editor.original.id.clone();
        let rename = name != editor.original.name;
        let describe = description != editor.original.description;
        let image = editor.image.clone().filter(|image| match image {
            None => editor.original.has_image,
            Some(path) => Some(path) != editor.original.image_path.as_ref(),
        });
        if rename {
            self.dispatch(AppCommand::Tags(TagCommand::RenameTag {
                tag_id: id.clone(),
                name,
            }));
        }
        if describe {
            self.dispatch(AppCommand::Tags(TagCommand::SetDescription {
                tag_id: id.clone(),
                description,
            }));
        }
        if let Some(image) = image {
            self.dispatch(AppCommand::Tags(TagCommand::SetImage { tag_id: id, image }));
        }
        self.tag_editor = None;
        cx.notify();
    }

    pub(crate) fn render_tag_editor(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let Some(editor) = &self.tag_editor else {
            return div().into_any_element();
        };
        let t = theme();
        let count = editor
            .description
            .read(cx)
            .text()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .count();
        let image = editor
            .image
            .clone()
            .unwrap_or_else(|| editor.original.image_path.clone());
        let can_save = count <= 240 && !editor.name.read(cx).text().trim().is_empty();
        let card = div()
            .w(px(440.))
            .p_5()
            .rounded_lg()
            .bg(t.bg_surface)
            .border_1()
            .border_color(t.border_modal)
            .flex()
            .flex_col()
            .gap_3()
            .text_color(t.text_primary)
            .child(div().text_lg().child("Edit tag"))
            .child("Name")
            .child(editor.name.clone())
            .child(format!(
                "Description · {} / 240 remaining",
                240_i64 - count as i64
            ))
            .child(editor.description.clone())
            .when_some(image, |card, path| {
                card.child(
                    img(path)
                        .size(px(96.))
                        .rounded_lg()
                        .object_fit(gpui::ObjectFit::Cover),
                )
            })
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(secondary_button(
                        "tag-image-choose",
                        "Choose image…",
                        Some(Box::new(cx.listener(|this, _, _, cx| {
                            let id = this.tag_editor.as_ref().map(|e| e.original.id.clone());
                            this.choose_image(cx, move |this, path, cx| {
                                if let Some(editor) = this
                                    .tag_editor
                                    .as_mut()
                                    .filter(|e| Some(&e.original.id) == id.as_ref())
                                {
                                    editor.image = Some(Some(path));
                                    cx.notify();
                                }
                            });
                        }))),
                    ))
                    .child(secondary_button(
                        "tag-image-remove",
                        "Remove image",
                        Some(Box::new(cx.listener(|this, _, _, cx| {
                            if let Some(editor) = this.tag_editor.as_mut() {
                                editor.image = Some(None);
                                cx.notify();
                            }
                        }))),
                    )),
            )
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(secondary_button(
                        "tag-edit-cancel",
                        "Cancel",
                        Some(Box::new(cx.listener(|this, _, _, cx| {
                            this.tag_editor = None;
                            cx.notify();
                        }))),
                    ))
                    .child(primary_button(
                        "tag-edit-save",
                        "Save",
                        can_save.then(|| {
                            Box::new(cx.listener(|this, _, _, cx| this.save_tag_editor(cx)))
                                as crate::components::form::OnClick
                        }),
                    )),
            );
        modal_layer(
            "tag-edit-backdrop",
            card,
            Some(Box::new(cx.listener(|this, _, _, cx| {
                this.tag_editor = None;
                cx.notify();
            }))),
        )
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
        self.tag_editor = None;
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
