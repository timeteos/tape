//! Cover tiles and search in the metadata editor, with selectable captions and credits.

use std::rc::Rc;

use gpui::prelude::*;
use gpui::{App, ClickEvent, Context, ObjectFit, div, img, px, rems};
use tape_app::{CoverCandidate, TrackField};

use super::super::draft::{CoverKind, disc_label, only_missing};
use super::super::{CoverDraft, MetadataEditor};
use crate::components::cover_search::{CoverSearch, OnUse, SearchOwner, render_cover_search};
use crate::components::selectable_text::selectable_text;
use crate::components::tooltip::Tooltip;
use crate::components::ui::{
    OnClick, checkbox, field_label, ghost_icon_button, h_flex, link_button, v_flex,
};
use crate::helpers::tracks_text;
use crate::icons::Icon;
use crate::root::TapeRoot;
use crate::theme::theme;

impl TapeRoot {
    pub(super) fn render_editor_covers(
        &self,
        search: &CoverSearch,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let on_search: OnClick = Box::new(cx.listener(|this, _: &ClickEvent, _, cx| {
            this.search_covers(SearchOwner::Editor, cx);
        }));
        let on_use: OnUse = {
            let this = cx.entity().downgrade();
            Rc::new(move |index, candidate: &CoverCandidate, _, cx: &mut App| {
                let candidate = candidate.clone();
                let _ = this.update(cx, |this, cx| {
                    this.download_search_cover(
                        SearchOwner::Editor,
                        index,
                        move |this, path, cx| {
                            if let Some(editor) = this.editor_mut() {
                                if let Some(draft) = editor.draft_mut(editor.cover_target) {
                                    *draft = CoverDraft::Image {
                                        path,
                                        preview: candidate.thumbnail_path.clone(),
                                        source: Some(format!(
                                            "{} · {} · MusicBrainz {}",
                                            candidate.release_title,
                                            candidate.artist_credit,
                                            candidate.release_mbid
                                        )),
                                    };
                                }
                                editor.covers = None;
                                cx.notify();
                            }
                        },
                        cx,
                    );
                });
            })
        };
        // The disc the cover is for, if it is a disc's.
        let disc = self.editor().and_then(|editor| {
            let index = editor.cover_target?;
            editor.disc_covers.get(index).map(|d| d.disc)
        });
        v_flex()
            .gap_3()
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .child(selectable_text(
                                "editor-cover-search-title",
                                format!(
                                    "Find artwork · {} · {}{}",
                                    search.album,
                                    search.artist,
                                    disc.map(|disc| format!(" · {}", disc_label(disc)))
                                        .unwrap_or_default()
                                ),
                            )),
                    )
                    .child(link_button(
                        "editor-covers-back",
                        "Back",
                        Some(Box::new(cx.listener(|this, _: &ClickEvent, _, cx| {
                            if let Some(editor) = this.editor_mut() {
                                editor.covers = None;
                            }
                            cx.notify();
                        }))),
                    )),
            )
            .child(render_cover_search(search, on_search, on_use))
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
        let can_look_up = self.status_view.can_import;
        let has_album = self.editor_text(TrackField::Album, cx).is_some()
            && (self.editor_text(TrackField::AlbumArtist, cx).is_some()
                || self.editor_text(TrackField::Artist, cx).is_some());
        let draft = editor.draft(target).unwrap();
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
        let path = match draft {
            CoverDraft::Image { preview, .. } => Some(preview.clone()),
            CoverDraft::Keep => tracks().find_map(|d| d.artwork_path.clone()),
            CoverDraft::Clear => None,
        };
        let preview = match path {
            Some(path) => img(path)
                .size_full()
                .object_fit(ObjectFit::Cover)
                .with_fallback(fallback)
                .into_any_element(),
            None => fallback(),
        };
        let choose: Option<OnClick> = editable.then(|| -> OnClick {
            Box::new(
                cx.listener(move |this, _: &ClickEvent, _, cx| this.choose_cover_file(target, cx)),
            )
        });
        let find: Option<OnClick> = (editable && has_album).then(|| -> OnClick {
            Box::new(cx.listener(move |this, _: &ClickEvent, _, cx| {
                this.open_editor_cover_search(target, cx)
            }))
        });
        let remove: Option<OnClick> = (editable
            && (has_cover || kind == CoverKind::Set)
            && kind != CoverKind::Clear)
            .then(|| -> OnClick {
                Box::new(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    if let Some(draft) = this
                        .editor_mut()
                        .and_then(|editor| editor.draft_mut(target))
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
                    .and_then(|editor| editor.draft_mut(target))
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
        elements.push(link_button(
            id("editor-cover-choose", "editor-disc-cover-choose"),
            "Choose image…",
            choose,
        ));
        if can_look_up {
            elements.push(
                div()
                    .id(id("editor-cover-find", "editor-disc-cover-find"))
                    .when(!has_album, |this| {
                        this.tooltip(Tooltip::builder(
                            "Needs an album and an artist".into(),
                            Vec::new(),
                        ))
                    })
                    .child(link_button(
                        id("editor-cover-find-button", "editor-disc-cover-find-button"),
                        "Find online…",
                        find,
                    ))
                    .into_any_element(),
            );
        }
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
