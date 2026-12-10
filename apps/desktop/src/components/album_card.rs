//! Flat album card element for `UniformGrid`.
//!
//! Avoids per-card nested Taffy flex/block trees and text-measure callbacks during
//! fast rail scrubbing: only the cover image (when drawn) and optional status
//! badge are laid out as child elements, while the title, artist, and year paint
//! directly from GPUI's width-independent line cache in one shared layer.

use std::sync::Arc;

use gpui::prelude::*;
use gpui::{
    AnyElement, App, Bounds, ContentMask, Element, FontWeight, GlobalElementId, InspectorElementId,
    IntoElement, LayoutId, LineLayout, ObjectFit, Pixels, Style, TextStyle, Window, canvas, div,
    img, point, px, relative, rems, size,
};
use tape_app::{AlbumRowViewModel, Page};

use crate::assets::MONO_FONT_FAMILY;
use crate::components::downloads::collection_badge;
use crate::components::drag::{DragPreview, DraggedCollections};
use crate::components::track_row::{
    paint_line, paint_note, paint_truncated_line, prepaint_at, rounded_fill, shape,
};
use crate::components::ui::{CARD_CAPTION_HEIGHT, artwork_file};
use crate::root::{Selection, TapeRoot};
use crate::theme::theme;

const CAPTION_TOP_PAD: f32 = 7.;
const TITLE_HEIGHT: f32 = 18.;
const SUBTITLE_HEIGHT: f32 = 16.;
const BADGE_SIZE: f32 = 14.;
const BADGE_GAP: f32 = 4.;
const YEAR_GAP: f32 = 8.;
const SELECTED_DILATE: f32 = 4.;

/// Shared shaped-style constants computed once per album grid frame.
pub(crate) struct AlbumCardStyles {
    title: TextStyle,
    subtitle: TextStyle,
    year: TextStyle,
    title_ellipsis: Arc<LineLayout>,
    subtitle_ellipsis: Arc<LineLayout>,
    note: Arc<LineLayout>,
}

impl AlbumCardStyles {
    pub(crate) fn new(window: &Window) -> Self {
        let base = window.text_style();
        let mut title = base.clone();
        title.font_size = rems(13. / 16.).into();
        title.font_weight = FontWeight::SEMIBOLD;

        let mut subtitle = base.clone();
        subtitle.font_size = rems(0.75).into();

        let mut year = subtitle.clone();
        year.font_family = MONO_FONT_FAMILY.into();

        let mut note_style = base;
        note_style.font_size = rems(1.25).into();

        Self {
            title_ellipsis: shape("…", &title, window),
            subtitle_ellipsis: shape("…", &subtitle, window),
            note: shape("♪", &note_style, window),
            title,
            subtitle,
            year,
        }
    }
}

/// Display-only album card while scrubbing the rail: keeps the cover artwork
/// and download badge, skipping interactive wrappers and drag/menu closures.
pub(crate) fn scrub_album_card(
    album: &AlbumRowViewModel,
    styles: Arc<AlbumCardStyles>,
) -> AnyElement {
    GridAlbumCardContent {
        album: album.clone(),
        selected: false,
        styles,
    }
    .into_any_element()
}

pub(crate) fn grid_album_card(
    index: usize,
    album: &AlbumRowViewModel,
    selected: bool,
    selection: &Selection,
    styles: Arc<AlbumCardStyles>,
    root: &gpui::Entity<TapeRoot>,
) -> AnyElement {
    let page = Page::Album(album.id.clone());
    let dragged = DraggedCollections::of(selection, &page, &album.title);
    let open_menu = TapeRoot::collection_context_menu_opener(
        page.clone(),
        &album.title,
        album.files,
        false,
        root.clone(),
    );
    let external_root = root.clone();
    let root = root.clone();
    let title = album.title.clone();
    div()
        .id(("album-card", index))
        .size_full()
        .rounded_sm()
        .cursor_pointer()
        .hover(|style| style.bg(theme().ghost_hover))
        .on_mouse_down(gpui::MouseButton::Right, open_menu)
        .on_drag(dragged, |dragged, _, _, cx| {
            DragPreview::new(&dragged.label, cx)
        })
        .external_drag_payload(move |dragged: &DraggedCollections, _, cx| {
            let page = dragged.page.clone();
            external_root.update(cx, |root, cx| {
                let scope = root.selection.collections_with(&page).export_scope();
                root.stage_external_drag(scope, cx)
            })
        })
        .on_click(move |event, _, cx| {
            root.update(cx, |this, cx| {
                this.collection_clicked(index, page.clone(), &title, event.modifiers(), cx);
            });
        })
        .child(GridAlbumCardContent {
            album: album.clone(),
            selected,
            styles,
        })
        .into_any_element()
}

struct GridAlbumCardContent {
    album: AlbumRowViewModel,
    selected: bool,
    styles: Arc<AlbumCardStyles>,
}

struct CardPaint {
    cover_bounds: Bounds<Pixels>,
    cover_img: Option<AnyElement>,
    badge: Option<AnyElement>,
    title_line: Arc<LineLayout>,
    title_bounds: Bounds<Pixels>,
    artist_line: Arc<LineLayout>,
    artist_bounds: Bounds<Pixels>,
    year_line: Option<(Arc<LineLayout>, Bounds<Pixels>)>,
}

impl IntoElement for GridAlbumCardContent {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for GridAlbumCardContent {
    type RequestLayoutState = ();
    type PrepaintState = CardPaint;

    fn id(&self) -> Option<gpui::ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = relative(1.).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> CardPaint {
        let cover_side = (bounds.size.height - px(CARD_CAPTION_HEIGHT))
            .min(bounds.size.width)
            .max(px(0.));
        let cover_bounds = Bounds::new(bounds.origin, size(cover_side, cover_side));
        let path = artwork_file(self.album.artwork.as_ref(), cover_side.as_f32(), window);
        let mut cover_img = path.map(|path| {
            let note = self.styles.note.clone();
            img(path)
                .size(cover_side)
                .aspect_square()
                .rounded_sm()
                .object_fit(ObjectFit::Cover)
                .with_fallback(move || {
                    let note = note.clone();
                    canvas(
                        |_, _, _| {},
                        move |bounds, (), window, _| {
                            paint_note(bounds, &note, window);
                        },
                    )
                    .size(cover_side)
                    .into_any_element()
                })
                .into_any_element()
        });
        if let Some(cover) = &mut cover_img {
            prepaint_at(cover, cover_bounds, window, cx);
        }

        let caption_top = bounds.top() + cover_side + px(CAPTION_TOP_PAD);
        let mut badge = collection_badge(&self.album.files);
        let badge_reserved = if let Some(badge_el) = &mut badge {
            let badge_bounds = Bounds::new(
                point(
                    bounds.right() - px(BADGE_SIZE),
                    caption_top + (px(TITLE_HEIGHT) - px(BADGE_SIZE)) / 2.,
                ),
                size(px(BADGE_SIZE), px(BADGE_SIZE)),
            );
            prepaint_at(badge_el, badge_bounds, window, cx);
            px(BADGE_SIZE + BADGE_GAP)
        } else {
            px(0.)
        };

        let title_bounds = Bounds::new(
            point(bounds.left(), caption_top),
            size(
                (bounds.size.width - badge_reserved).max(px(0.)),
                px(TITLE_HEIGHT),
            ),
        );
        let title_line = shape(&self.album.title, &self.styles.title, window);

        let subtitle_top = caption_top + px(TITLE_HEIGHT);
        let year_line = self.album.year.map(|year| {
            let text = year.to_string();
            let line = shape(&text, &self.styles.year, window);
            let y_bounds = Bounds::new(
                point(bounds.right() - line.width, subtitle_top),
                size(line.width, px(SUBTITLE_HEIGHT)),
            );
            (line, y_bounds)
        });
        let year_reserved = year_line
            .as_ref()
            .map_or(px(0.), |(line, _)| line.width + px(YEAR_GAP));
        let artist_bounds = Bounds::new(
            point(bounds.left(), subtitle_top),
            size(
                (bounds.size.width - year_reserved).max(px(0.)),
                px(SUBTITLE_HEIGHT),
            ),
        );
        let artist_line = shape(&self.album.artist, &self.styles.subtitle, window);

        CardPaint {
            cover_bounds,
            cover_img,
            badge,
            title_line,
            title_bounds,
            artist_line,
            artist_bounds,
            year_line,
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        state: &mut CardPaint,
        window: &mut Window,
        cx: &mut App,
    ) {
        let t = theme();
        let radius = rems(0.25).to_pixels(window.rem_size());
        if self.selected {
            rounded_fill(
                bounds.dilate(px(SELECTED_DILATE)),
                radius,
                t.ghost_selected,
                window,
            );
        }

        if let Some(cover) = &mut state.cover_img {
            window.with_content_mask(
                Some(ContentMask {
                    bounds: state.cover_bounds,
                }),
                |window| cover.paint(window, cx),
            );
        } else {
            paint_note(state.cover_bounds, &self.styles.note, window);
        }

        if let Some(badge) = &mut state.badge {
            badge.paint(window, cx);
        }

        let caption_bounds = Bounds::new(
            point(bounds.left(), state.title_bounds.top()),
            size(bounds.size.width, px(TITLE_HEIGHT + SUBTITLE_HEIGHT)),
        );
        window.with_content_mask(
            Some(ContentMask {
                bounds: caption_bounds,
            }),
            |window| {
                window.paint_layer(caption_bounds, |window| {
                    paint_truncated_line(
                        &state.title_line,
                        state.title_bounds,
                        t.text_primary.into(),
                        &self.styles.title_ellipsis,
                        window,
                    );
                    paint_truncated_line(
                        &state.artist_line,
                        state.artist_bounds,
                        t.text_muted.into(),
                        &self.styles.subtitle_ellipsis,
                        window,
                    );
                    if let Some((line, y_bounds)) = &state.year_line {
                        paint_line(
                            line,
                            y_bounds.origin,
                            y_bounds.size.height,
                            t.text_faint.into(),
                            None,
                            window,
                        );
                    }
                });
            },
        );
    }
}
