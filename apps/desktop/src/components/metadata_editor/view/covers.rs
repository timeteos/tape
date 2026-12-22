//! Cover tiles and search in the metadata editor, with selectable captions and credits.

use std::rc::Rc;

use gpui::prelude::*;
use gpui::{App, ClickEvent, Context, Img, ObjectFit, div, img, px, rems};

use tape_app::ArtistImageSlot;

use super::super::draft::{CoverKind, disc_label, only_missing};
use super::super::{CoverDraft, CoverTarget, EditorArtistImages, MetadataEditor};
use crate::components::cover_search::{CoverScreen, CoverSearch, OnBack, SearchOwner};
use crate::components::selectable_text::selectable_text;
use crate::components::tooltip::Tooltip;
use crate::components::ui::{
    OnClick, artwork_img, checkbox, field_label, ghost_icon_button, h_flex, icon, link_button,
    secondary_button, v_flex,
};
use crate::helpers::tracks_text;
use crate::icons::Icon;
use crate::root::TapeRoot;
use crate::theme::theme;

impl TapeRoot {
    /// The cover screen of the editor, in place of its form. `back_label` is
    /// the editor's title.
    pub(super) fn render_editor_covers(
        &self,
        search: &CoverSearch,
        back_label: &str,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let this = cx.entity().downgrade();
        let back: OnBack = Rc::new(move |_, _, cx: &mut App| {
            let _ = this.update(cx, |this, cx| {
                if let Some(editor) = this.editor_mut() {
                    editor.covers = None;
                }
                cx.notify();
            });
        });
        let target = self
            .editor()
            .map(|editor| editor.cover_target)
            .unwrap_or(CoverTarget::Album);
        let (title, summary, use_label) = match target {
            CoverTarget::Artist(ArtistImageSlot::Default) => (
                "List photo".to_owned(),
                "Sets the default artist photo; nothing is saved until you save.".to_owned(),
                "Use this photo".to_owned(),
            ),
            CoverTarget::Artist(ArtistImageSlot::Banner) => (
                "Artist view photo".to_owned(),
                "Sets the optional artist view photo; nothing is saved until you save.".to_owned(),
                "Use this photo".to_owned(),
            ),
            CoverTarget::Disc(index) => {
                let disc = self
                    .editor()
                    .and_then(|editor| editor.disc_covers.get(index).map(|d| d.disc));
                (
                    match disc {
                        Some(disc) => format!("Cover · {}", disc_label(disc)),
                        None => "Cover".to_owned(),
                    },
                    "Sets the cover in the album changes; nothing is saved until you save."
                        .to_owned(),
                    "Use this cover".to_owned(),
                )
            }
            CoverTarget::Album => (
                "Cover".to_owned(),
                "Sets the cover in the album changes; nothing is saved until you save.".to_owned(),
                "Use this cover".to_owned(),
            ),
        };
        let screen = CoverScreen {
            owner: SearchOwner::Editor,
            back_label: back_label.to_owned(),
            back: Some(back),
            // Closing the cover screen closes the editor: same discard check as the backdrop.
            close: Box::new(cx.listener(|this, _: &ClickEvent, window, cx| {
                if this.can_replace_editor(cx) {
                    this.close_overlay(window, cx);
                }
            })),
            title,
            choose: Some(Box::new(cx.listener(|this, _: &ClickEvent, _, cx| {
                let target = this
                    .editor()
                    .map(|editor| editor.cover_target)
                    .unwrap_or(CoverTarget::Album);
                this.choose_cover_file(target, cx)
            }))),
            summary,
            use_label,
            on_use: Some(Box::new(cx.listener(|this, _: &ClickEvent, _, cx| {
                this.download_selected_cover(
                    SearchOwner::Editor,
                    |this, path, candidate, cx| {
                        if let Some(editor) = this.editor_mut() {
                            if let Some(draft) = editor.draft_mut(editor.cover_target) {
                                *draft = CoverDraft::Image {
                                    path,
                                    preview: candidate.thumbnail_path.clone(),
                                    source: Some(candidate.provenance()),
                                };
                            }
                            editor.covers = None;
                            cx.notify();
                        }
                    },
                    cx,
                );
            }))),
            notice: None,
        };
        self.render_cover_screen(search, screen, cx)
    }

    /// Both editable images for a single artist: default list photo (round)
    /// and optional artist view photo (square).
    pub(super) fn render_artist_images_section(
        &self,
        editor: &MetadataEditor,
        images: &EditorArtistImages,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let default_tile = self.render_artist_photo_tile(
            editor,
            images,
            ArtistImageSlot::Default,
            "List photo",
            true,
            cx,
        );
        let banner_tile = self.render_artist_photo_tile(
            editor,
            images,
            ArtistImageSlot::Banner,
            "Artist view photo",
            false,
            cx,
        );
        v_flex()
            .gap_2()
            .child(field_label("Artist photos"))
            .child(
                h_flex()
                    .gap_4()
                    .items_start()
                    .child(default_tile)
                    .child(banner_tile),
            )
            .into_any_element()
    }

    fn render_artist_photo_tile(
        &self,
        editor: &MetadataEditor,
        images: &EditorArtistImages,
        slot: ArtistImageSlot,
        heading: &'static str,
        round: bool,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let t = theme();
        let editable = !editor.is_busy();
        let draft = images.draft(slot);
        let kind = draft.kind();
        let (has_current, current_artwork) = match slot {
            ArtistImageSlot::Default => (
                images.current.image.is_some(),
                images.current.avatar_artwork.as_ref(),
            ),
            ArtistImageSlot::Banner => (
                images.current.banner.is_some(),
                images.current.banner_artwork.as_ref(),
            ),
        };
        let caption = match draft {
            CoverDraft::Image { source, .. } => Some(match source {
                Some(source) => format!("New photo · {source}"),
                None => "New photo".to_owned(),
            }),
            CoverDraft::Clear => Some("Will be removed".to_owned()),
            CoverDraft::Keep => match (slot, has_current) {
                (ArtistImageSlot::Default, false) => Some("Used in lists and as fallback".into()),
                (ArtistImageSlot::Default, true) => Some("Used in lists".into()),
                (ArtistImageSlot::Banner, false) => Some("Optional · uses list photo".into()),
                (ArtistImageSlot::Banner, true) => Some("Used in artist view".into()),
            },
        };
        let size = 112.;
        let fallback = move || {
            let t = theme();
            h_flex()
                .size_full()
                .bg(t.artwork_fallback_bg)
                .justify_center()
                .child(icon(Icon::Person, 32., t.artwork_fallback_text))
                .into_any_element()
        };
        let style = move |image: Img| {
            image
                .when(round, |img| img.rounded_full())
                .object_fit(ObjectFit::Cover)
                .with_fallback(fallback)
        };
        let preview = match (draft, current_artwork) {
            (CoverDraft::Image { preview, .. }, _) => {
                style(img(preview.clone()).size_full()).into_any_element()
            }
            (CoverDraft::Keep, Some(artwork)) => artwork_img(artwork, style),
            _ => fallback(),
        };
        let slot_key: usize = match slot {
            ArtistImageSlot::Default => 0,
            ArtistImageSlot::Banner => 1,
        };
        let edit: Option<OnClick> = editable.then(|| -> OnClick {
            Box::new(cx.listener(move |this, _: &ClickEvent, _, cx| {
                this.open_editor_cover_search(CoverTarget::Artist(slot), cx)
            }))
        });
        let remove: Option<OnClick> = (editable
            && (has_current || kind == CoverKind::Set)
            && kind != CoverKind::Clear)
            .then(|| -> OnClick {
                Box::new(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    if let Some(draft) = this
                        .editor_mut()
                        .and_then(|editor| editor.draft_mut(CoverTarget::Artist(slot)))
                    {
                        *draft = CoverDraft::Clear;
                    }
                    cx.notify();
                }))
            });
        let revert: Option<OnClick> = (editable && kind != CoverKind::Keep).then(|| -> OnClick {
            Box::new(cx.listener(move |this, _: &ClickEvent, _, cx| {
                if let Some(draft) = this
                    .editor_mut()
                    .and_then(|editor| editor.draft_mut(CoverTarget::Artist(slot)))
                {
                    *draft = CoverDraft::Keep;
                }
                cx.notify();
            }))
        });

        let image_box = div()
            .size_full()
            .when(round, |frame| frame.rounded_full())
            .when(!round, |frame| frame.rounded_md())
            .overflow_hidden()
            .when(kind == CoverKind::Clear, |this| this.opacity(0.5))
            .child(preview);
        let tile = div()
            .size(px(size))
            .flex_none()
            .relative()
            .child(image_box)
            .children(remove.map(|on_click| {
                div()
                    .absolute()
                    .top_1()
                    .right_1()
                    .rounded_sm()
                    .bg(t.bg_surface)
                    .child(ghost_icon_button(
                        ("editor-artist-photo-remove", slot_key),
                        Icon::Close,
                        on_click,
                    ))
                    .id(("editor-artist-photo-remove-tooltip", slot_key))
                    .tooltip(Tooltip::builder("Remove photo".into(), Vec::new()))
            }))
            .children(edit.map(|on_click| {
                div()
                    .absolute()
                    .bottom_1()
                    .left_1()
                    .rounded_sm()
                    .bg(t.bg_surface)
                    .child(secondary_button(
                        ("editor-artist-photo-edit", slot_key),
                        if has_current || kind == CoverKind::Set {
                            "Edit"
                        } else {
                            "Add"
                        },
                        Some(on_click),
                    ))
            }));

        v_flex()
            .w(px(150.))
            .gap_1()
            .child(div().text_xs().text_color(t.text_secondary).child(heading))
            .child(tile)
            .children(caption.map(|caption| {
                div()
                    .min_w_0()
                    .line_clamp(2)
                    .text_size(rems(11. / 16.))
                    .text_color(t.text_muted)
                    .child(selectable_text(
                        ("editor-artist-photo-caption", slot_key),
                        caption,
                    ))
            }))
            .children(revert.map(|on_click| {
                link_button(
                    ("editor-artist-photo-revert", slot_key),
                    "Revert",
                    Some(on_click),
                )
            }))
            .into_any_element()
    }

    pub(super) fn render_cover_column(
        &self,
        editor: &MetadataEditor,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let t = theme();
        let loaded = editor.loaded.as_deref().unwrap_or_default();
        let with_cover = loaded
            .iter()
            .filter(|d| d.track.cover_art.is_some())
            .count();
        let mut covers: Vec<_> = Vec::new();
        for details in loaded {
            if details.track.cover_art.is_some() && !covers.contains(&details.track.cover_art) {
                covers.push(details.track.cover_art);
            }
        }
        let caption = match &editor.cover {
            CoverDraft::Image { source, .. } => Some(match source {
                Some(source) => format!("New cover · {source}"),
                None => "New cover".to_owned(),
            }),
            CoverDraft::Clear => Some("Will be removed".to_owned()),
            CoverDraft::Keep => match covers.len() {
                0 | 1 if with_cover == loaded.len() => None,
                0 => None,
                1 => Some(format!(
                    "On {} of {}",
                    with_cover,
                    tracks_text(loaded.len())
                )),
                n => Some(format!("{n} covers")),
            },
        };
        let show_only_missing = matches!(editor.cover, CoverDraft::Image { .. })
            && with_cover > 0
            && (with_cover < loaded.len() || editor.cover_only_missing == Some(true));
        let only_missing = only_missing(with_cover, loaded.len(), editor.cover_only_missing);

        v_flex()
            .w(px(160.))
            .max_w_full()
            .flex_none()
            .gap_1()
            .children(self.render_cover_tile(editor, None, 160., caption, cx))
            .when(show_only_missing, |this| {
                this.child(
                    h_flex()
                        .id("editor-cover-only-missing")
                        .gap_1()
                        .cursor_pointer()
                        .text_xs()
                        .text_color(t.text_secondary)
                        .child(checkbox(only_missing))
                        .child(format!(
                            "Only the {} without a cover",
                            tracks_text(loaded.len() - with_cover)
                        ))
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            if let Some(editor) = this.editor_mut() {
                                editor.cover_only_missing = Some(!only_missing);
                            }
                            cx.notify();
                        })),
                )
            })
            .into_any_element()
    }

    /// The cover of `target` (`None` the selection's, `Some(i)` a disc's):
    /// the tile, its caption and its buttons.
    fn render_cover_tile(
        &self,
        editor: &MetadataEditor,
        target: Option<usize>,
        size: f32,
        caption: Option<String>,
        cx: &mut Context<Self>,
    ) -> Vec<gpui::AnyElement> {
        let t = theme();
        let editable = !editor.is_busy();
        let cover_target = match target {
            None => CoverTarget::Album,
            Some(index) => CoverTarget::Disc(index),
        };
        let draft = editor.draft(cover_target).unwrap();
        let tracks = || {
            editor
                .loaded
                .as_deref()
                .unwrap_or_default()
                .iter()
                .filter(|d| {
                    target.is_none_or(|index| d.track.disc_number == editor.disc_covers[index].disc)
                })
        };
        let has_cover = tracks().any(|d| d.track.cover_art.is_some());
        let kind = draft.kind();
        let id = |whole: &'static str, disc: &'static str| -> gpui::ElementId {
            match target {
                None => whole.into(),
                Some(index) => (disc, index).into(),
            }
        };
        let fallback = move || {
            h_flex()
                .size_full()
                .bg(t.artwork_fallback_bg)
                .justify_center()
                .text_color(t.artwork_fallback_text)
                .when(target.is_none(), |this| this.text_xl())
                .child("♪")
                .into_any_element()
        };
        let style = move |image: Img| image.object_fit(ObjectFit::Cover).with_fallback(fallback);
        let preview = match (draft, tracks().find_map(|d| d.artwork.as_ref())) {
            (CoverDraft::Image { preview, .. }, _) => {
                style(img(preview.clone()).size_full()).into_any_element()
            }
            (CoverDraft::Keep, Some(artwork)) => artwork_img(artwork, style),
            _ => fallback(),
        };
        // The cover screen: a local file or an online search.
        let edit: Option<OnClick> = editable.then(|| -> OnClick {
            Box::new(cx.listener(move |this, _: &ClickEvent, _, cx| {
                this.open_editor_cover_search(cover_target, cx)
            }))
        });
        let remove: Option<OnClick> = (editable
            && (has_cover || kind == CoverKind::Set)
            && kind != CoverKind::Clear)
            .then(|| -> OnClick {
                Box::new(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    if let Some(draft) = this
                        .editor_mut()
                        .and_then(|editor| editor.draft_mut(cover_target))
                    {
                        *draft = CoverDraft::Clear;
                    }
                    cx.notify();
                }))
            });
        let revert: Option<OnClick> = (editable && kind != CoverKind::Keep).then(|| -> OnClick {
            Box::new(cx.listener(move |this, _: &ClickEvent, _, cx| {
                if let Some(draft) = this
                    .editor_mut()
                    .and_then(|editor| editor.draft_mut(cover_target))
                {
                    *draft = CoverDraft::Keep;
                }
                cx.notify();
            }))
        });
        let tile = div()
            .size(px(size))
            .max_w_full()
            .relative()
            .rounded_md()
            .overflow_hidden()
            .when(kind == CoverKind::Clear, |this| this.opacity(0.5))
            .child(preview)
            .children(remove.map(|on_click| {
                div()
                    .absolute()
                    .top_1()
                    .right_1()
                    .rounded_sm()
                    .bg(t.bg_surface)
                    .child(ghost_icon_button(
                        id("editor-cover-remove", "editor-disc-cover-remove"),
                        Icon::Close,
                        on_click,
                    ))
                    .id(id(
                        "editor-cover-remove-tooltip",
                        "editor-disc-cover-remove-tooltip",
                    ))
                    .tooltip(Tooltip::builder("Remove cover".into(), Vec::new()))
            }))
            .children(edit.map(|on_click| {
                div()
                    .absolute()
                    .bottom_1()
                    .left_1()
                    .rounded_sm()
                    .bg(t.bg_surface)
                    .child(secondary_button(
                        id("editor-cover-edit", "editor-disc-cover-edit"),
                        "Edit",
                        Some(on_click),
                    ))
            }));
        let mut elements = vec![tile.into_any_element()];
        elements.extend(caption.map(|caption| {
            div()
                .min_w_0()
                .line_clamp(3)
                .text_size(rems(11. / 16.))
                .text_color(t.text_muted)
                .child(selectable_text(
                    id("editor-cover-caption", "editor-disc-cover-caption"),
                    caption,
                ))
                .into_any_element()
        }));
        elements.extend(revert.map(|on_click| {
            link_button(
                id("editor-cover-revert", "editor-disc-cover-revert"),
                if target.is_none() {
                    "Revert cover"
                } else {
                    "Revert"
                },
                Some(on_click),
            )
        }));
        elements
    }

    /// An album of several discs: a tile per disc to give it its own cover.
    pub(super) fn render_disc_covers(
        &self,
        editor: &MetadataEditor,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let t = theme();
        let tiles = editor.disc_covers.iter().enumerate().map(|(index, disc)| {
            let caption = match disc.draft {
                CoverDraft::Image { .. } => Some("New cover".to_owned()),
                CoverDraft::Clear => Some("Will be removed".to_owned()),
                CoverDraft::Keep => None,
            };
            v_flex()
                .w(px(96.))
                .flex_none()
                .gap_1()
                .child(
                    div()
                        .text_xs()
                        .text_color(t.text_secondary)
                        .child(disc_label(disc.disc)),
                )
                .children(self.render_cover_tile(editor, Some(index), 96., caption, cx))
        });
        v_flex()
            .gap_2()
            .child(field_label("Disc covers"))
            .child(div().flex().flex_wrap().gap_3().children(tiles))
            .into_any_element()
    }
}
