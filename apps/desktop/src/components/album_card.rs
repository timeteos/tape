//! Direct-painted album grid cards and single-grid pointer dispatcher for
//! `UniformGrid`.
//!
//! Avoids per-card `Div` wrappers, nested Taffy trees, child image and icon
//! elements, and per-card event closures: all visible cards prepaint and paint
//! in two shared scene layers. Overscan cards only decode their cover and,
//! once decoded, upload it to the sprite atlas without drawing it. Shaped text
//! lines are cached across scroll frames by album, and cover files are
//! resolved from the album's current artwork every frame.

use std::{
    cell::{OnceCell, RefCell},
    collections::HashMap,
    rc::Rc,
    sync::Arc,
};

use gpui::prelude::*;
use gpui::{
    AnyElement, App, Bounds, CursorStyle, DispatchPhase, Entity, EntityId, FontWeight, Hitbox,
    HitboxBehavior, LineLayout, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels,
    Point, RenderImage, TextStyle, Window, point, px, rems, size,
};
use smallvec::SmallVec;
use tape_app::{AlbumRowViewModel, CollectionFiles, ListingWindow, Page};
use tape_core::AlbumId;

use crate::assets::MONO_FONT_FAMILY;
use crate::components::drag::{CollectionDrag, DragPreview, DraggedCollections};
use crate::components::progress::half_disc;
use crate::components::track_row::{
    color_hash, load_cover_resource, paint_cover_image, paint_line, paint_note_glyph,
    paint_svg_icon, paint_truncated_line, prepaint_at, rounded_fill, shape,
};
use crate::components::ui::{CARD_CAPTION_HEIGHT, CoverResourceCache};
use crate::components::uniform_grid::{DirectGridItems, DirectGridLayout, UniformGrid};
use crate::icons::Icon;
use crate::root::{Selection, TapeRoot};
use crate::theme::theme;

const CAPTION_TOP_PAD: f32 = 7.;
const TITLE_HEIGHT: f32 = 18.;
const SUBTITLE_HEIGHT: f32 = 16.;
const BADGE_SIZE: f32 = 14.;
const BADGE_GAP: f32 = 4.;
const YEAR_GAP: f32 = 8.;
const SELECTED_DILATE: f32 = 4.;

struct CardStyles {
    title: TextStyle,
    subtitle: TextStyle,
    year: TextStyle,
    title_ellipsis: Arc<LineLayout>,
    subtitle_ellipsis: Arc<LineLayout>,
    note: Arc<LineLayout>,
}

impl CardStyles {
    fn new(window: &Window) -> Self {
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

struct CachedCard {
    title: String,
    artist: String,
    year: Option<u32>,
    title_line: Arc<LineLayout>,
    artist_line: Arc<LineLayout>,
    year_line: Option<Arc<LineLayout>>,
    last_used: u64,
}

impl CachedCard {
    fn matches(&self, album: &AlbumRowViewModel) -> bool {
        self.year == album.year && self.title == album.title && self.artist == album.artist
    }
}

#[derive(Default)]
struct CardCache {
    style_key: (u32, u32, u32),
    frame: u64,
    cards: HashMap<AlbumId, CachedCard>,
    covers: CoverResourceCache,
    artist_text: HashMap<String, Arc<LineLayout>>,
    year_text: HashMap<u32, Arc<LineLayout>>,
}

impl CardCache {
    const MAX_CACHED_CARDS: usize = 1024;

    fn prepare(&mut self, style_key: (u32, u32, u32)) {
        self.frame = self.frame.wrapping_add(1);
        if self.style_key != style_key {
            self.style_key = style_key;
            self.cards.clear();
            self.artist_text.clear();
            self.year_text.clear();
            return;
        }
        if self.cards.len() > Self::MAX_CACHED_CARDS {
            let cutoff = self.frame.saturating_sub(64);
            self.cards.retain(|_, card| card.last_used >= cutoff);
            if self.cards.len() > Self::MAX_CACHED_CARDS {
                let tight = self.frame.saturating_sub(2);
                self.cards.retain(|_, card| card.last_used >= tight);
            }
        }
        if self.artist_text.len() > 2048 {
            self.artist_text.clear();
        }
        if self.year_text.len() > 512 {
            self.year_text.clear();
        }
    }

    fn shape_artist(&mut self, text: &str, style: &TextStyle, window: &Window) -> Arc<LineLayout> {
        if let Some(line) = self.artist_text.get(text) {
            return line.clone();
        }
        let line = shape(text, style, window);
        self.artist_text.insert(text.to_owned(), line.clone());
        line
    }

    fn shape_year(&mut self, year: u32, style: &TextStyle, window: &Window) -> Arc<LineLayout> {
        if let Some(line) = self.year_text.get(&year) {
            return line.clone();
        }
        let line = shape(&year.to_string(), style, window);
        self.year_text.insert(year, line.clone());
        line
    }
}

struct CardPress {
    index: usize,
    page: Page,
    title: String,
    offset: Point<Pixels>,
}

/// Persistent pointer state and cross-frame shaped card cache for `Albums`.
#[derive(Default)]
pub(crate) struct AlbumGridInput {
    press: RefCell<Option<CardPress>>,
    cache: RefCell<CardCache>,
}

impl AlbumGridInput {
    pub(crate) fn clear(&self) {
        self.press.take();
    }
}

struct CardHit {
    index: usize,
    hitbox: Hitbox,
}

pub(crate) struct AlbumGridFrame {
    window: ListingWindow<AlbumRowViewModel>,
    input: Rc<AlbumGridInput>,
    notify: EntityId,
    hits: RefCell<SmallVec<[CardHit; 48]>>,
    styles: OnceCell<CardStyles>,
}

impl AlbumGridFrame {
    pub(crate) fn new(
        window: ListingWindow<AlbumRowViewModel>,
        input: Rc<AlbumGridInput>,
        notify: EntityId,
    ) -> Self {
        Self {
            window,
            input,
            notify,
            hits: RefCell::default(),
            styles: OnceCell::new(),
        }
    }

    fn album(&self, index: usize) -> Option<&AlbumRowViewModel> {
        self.window.row_at(index)
    }

    fn hit_index(&self, window: &Window) -> Option<(usize, Point<Pixels>)> {
        let hits = self.hits.borrow();
        let position = window.mouse_position();
        for hit in hits.iter() {
            if hit.hitbox.bounds.contains(&position) && hit.hitbox.is_hovered(window) {
                return Some((hit.index, hit.hitbox.origin));
            }
        }
        None
    }

    pub(crate) fn configure_grid(
        self: &Rc<Self>,
        grid: UniformGrid,
        root: Entity<TapeRoot>,
    ) -> UniformGrid {
        let frame = self.clone();
        let drag_root = root.clone();
        let external_root = root.clone();
        let input = self.input.clone();
        grid.on_drag(DraggedCollections::default(), move |dragged, _, _, cx| {
            let Some(press) = input.press.borrow_mut().take() else {
                return DragPreview::new(&"".into(), cx);
            };
            let drag = {
                let root = drag_root.read(cx);
                CollectionDrag::of(&root.selection, &press.page, &press.title)
            };
            dragged.start_at(drag, press.offset, cx)
        })
        .external_drag_payload(move |dragged: &DraggedCollections, _, cx| {
            let page = dragged.get()?.page.clone();
            external_root.update(cx, |root, cx| {
                let scope = root.selection.collections_with(&page).export_scope();
                root.stage_external_drag(scope, cx)
            })
        })
        .on_frame_paint(move |hitbox, window, cx| {
            frame.paint_input(hitbox, root, window, cx);
        })
    }

    fn paint_input(
        self: &Rc<Self>,
        grid_hitbox: &Hitbox,
        root: Entity<TapeRoot>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let mut hovered = (!cx.has_active_drag() && !window.last_input_was_touch())
            .then(|| self.hit_index(window).map(|(idx, _)| idx))
            .flatten();

        let frame = self.clone();
        window.on_mouse_event(move |_: &MouseMoveEvent, phase, window, cx| {
            if phase != DispatchPhase::Capture || cx.has_active_drag() {
                return;
            }
            let next = frame.hit_index(window).map(|(idx, _)| idx);
            if next != hovered {
                hovered = next;
                cx.notify(frame.notify);
            }
        });

        let grid = grid_hitbox.clone();
        let frame = self.clone();
        let down_root = root.clone();
        window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
            if phase == DispatchPhase::Capture {
                return;
            }
            if event.button == MouseButton::Left {
                frame.input.press.take();
            }
            let Some((index, origin)) = frame.hit_index(window) else {
                if event.button == MouseButton::Left && grid.is_hovered(window) {
                    cx.stop_propagation();
                }
                return;
            };
            let Some(album) = frame.album(index) else {
                return;
            };
            let page = Page::Album(album.id.clone());
            match event.button {
                MouseButton::Left => {
                    frame.input.press.replace(Some(CardPress {
                        index,
                        page,
                        title: album.title.clone(),
                        offset: origin - grid.origin,
                    }));
                }
                MouseButton::Right => {
                    let title = album.title.clone();
                    let files: CollectionFiles = album.files;
                    down_root.update(cx, |root, cx| {
                        root.open_collection_menu(&page, &title, files, event.position, window, cx);
                    });
                    cx.stop_propagation();
                }
                _ => {}
            }
        });

        let frame = self.clone();
        let mut press = None;
        window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
            if event.button != MouseButton::Left {
                return;
            }
            if phase == DispatchPhase::Capture {
                press = frame.input.press.take();
                return;
            }
            let Some(press) = press.take().filter(|_| !cx.has_active_drag()) else {
                return;
            };
            let target = frame.hit_index(window).map(|(idx, _)| idx);
            if target != Some(press.index) {
                cx.notify(frame.notify);
                return;
            }
            root.update(cx, |root, cx| {
                root.collection_clicked(press.index, press.page, &press.title, event.modifiers, cx);
            });
        });
    }
}

enum BadgeGraphic {
    Check(Bounds<Pixels>),
    HalfDisc(AnyElement),
}

struct PreparedCard {
    bounds: Bounds<Pixels>,
    hitbox: Option<Hitbox>,
    selected: bool,
    cover_bounds: Bounds<Pixels>,
    cover: Option<Arc<RenderImage>>,
    badge: Option<BadgeGraphic>,
    title_line: Arc<LineLayout>,
    title_bounds: Bounds<Pixels>,
    artist_line: Arc<LineLayout>,
    artist_bounds: Bounds<Pixels>,
    year_line: Option<(Arc<LineLayout>, Bounds<Pixels>)>,
}

enum PreparedGridCard {
    Placeholder(Bounds<Pixels>),
    Card(Box<PreparedCard>),
    /// A decoded cover of an overscan card, painted outside the grid's
    /// content mask: the scene culls it, but GPUI uploads it to the sprite
    /// atlas now, as its decode completes, instead of in the frame that
    /// scrolls the whole row into view.
    Offscreen(Bounds<Pixels>, Arc<RenderImage>),
}

/// Direct-painted virtual grid cards for the catalog Albums listing.
pub(crate) struct DirectAlbumGrid {
    frame: Rc<AlbumGridFrame>,
    panel_page: Option<Page>,
    selection: Selection,
    scrubbing: bool,
    prepared: SmallVec<[PreparedGridCard; 48]>,
}

impl DirectAlbumGrid {
    pub(crate) fn new(
        frame: Rc<AlbumGridFrame>,
        panel_page: Option<Page>,
        selection: Selection,
        scrubbing: bool,
    ) -> Self {
        Self {
            frame,
            panel_page,
            selection,
            scrubbing,
            prepared: SmallVec::new(),
        }
    }
}

impl DirectGridItems for DirectAlbumGrid {
    fn prepaint_grid(&mut self, layout: DirectGridLayout, window: &mut Window, cx: &mut App) {
        self.prepared.clear();
        self.frame.hits.borrow_mut().clear();

        let styles = self.frame.styles.get_or_init(|| CardStyles::new(window));
        let cover_side = (layout.item_height - px(CARD_CAPTION_HEIGHT))
            .min(layout.item_width)
            .max(px(0.));
        let t = theme();
        let style_key = (
            window.rem_size().as_f32().to_bits(),
            window.scale_factor().to_bits(),
            color_hash(t.text_primary),
        );
        self.frame.input.cache.borrow_mut().prepare(style_key);

        for row in layout.start_row..layout.end_row {
            let row_y = layout.bounds.origin.y
                + layout.top_padding
                + layout.row_stride * row
                + layout.scroll_offset.y;

            for col in 0..layout.columns {
                let index = row * layout.columns + col;
                if index >= layout.item_count {
                    break;
                }

                let card_bounds = Bounds::new(
                    point(
                        layout.bounds.origin.x
                            + layout.offset_x
                            + (layout.item_width + layout.gap) * col
                            + layout.scroll_offset.x,
                        row_y,
                    ),
                    size(layout.item_width, layout.item_height),
                );
                let visible = layout.bounds.intersect(&card_bounds);
                let Some(album) = self.frame.album(index) else {
                    if !visible.is_empty() {
                        self.prepared
                            .push(PreparedGridCard::Placeholder(card_bounds));
                    }
                    continue;
                };

                // Overscan cards: only pre-warm their cover image asset; skip
                // text shaping, hitboxes, and painting while offscreen.
                if visible.is_empty() {
                    let cover = self
                        .frame
                        .input
                        .cache
                        .borrow_mut()
                        .covers
                        .resolve_for_window(album.artwork.as_ref(), cover_side.as_f32(), window);
                    if let Some(image) = load_cover_resource(cover.as_ref(), window, cx) {
                        let cover_bounds =
                            Bounds::new(card_bounds.origin, size(cover_side, cover_side));
                        self.prepared
                            .push(PreparedGridCard::Offscreen(cover_bounds, image));
                    }
                    continue;
                }

                let (title_line, artist_line, year_line_layout, cover_res) = {
                    let mut cache = self.frame.input.cache.borrow_mut();
                    let cover = cache.covers.resolve_for_window(
                        album.artwork.as_ref(),
                        cover_side.as_f32(),
                        window,
                    );
                    let frame = cache.frame;
                    if let Some(cached) =
                        cache.cards.get_mut(&album.id).filter(|c| c.matches(album))
                    {
                        cached.last_used = frame;
                        (
                            cached.title_line.clone(),
                            cached.artist_line.clone(),
                            cached.year_line.clone(),
                            cover,
                        )
                    } else {
                        let title_line = shape(&album.title, &styles.title, window);
                        let artist_line =
                            cache.shape_artist(&album.artist, &styles.subtitle, window);
                        let year_line = album
                            .year
                            .map(|year| cache.shape_year(year, &styles.year, window));
                        cache.cards.insert(
                            album.id.clone(),
                            CachedCard {
                                title: album.title.clone(),
                                artist: album.artist.clone(),
                                year: album.year,
                                title_line: title_line.clone(),
                                artist_line: artist_line.clone(),
                                year_line: year_line.clone(),
                                last_used: frame,
                            },
                        );
                        (title_line, artist_line, year_line, cover)
                    }
                };

                let cover_bounds = Bounds::new(card_bounds.origin, size(cover_side, cover_side));
                let cover = load_cover_resource(cover_res.as_ref(), window, cx);

                let caption_top = card_bounds.top() + cover_side + px(CAPTION_TOP_PAD);
                let available = self
                    .frame
                    .window
                    .metadata
                    .availability
                    .as_ref()
                    .map_or(album.files.local, |reports| {
                        reports.albums.get(&album.id).copied().unwrap_or_default()
                    });
                let (badge, badge_reserved) = if available > 0 && available == album.files.tracks {
                    let badge_bounds = Bounds::new(
                        point(
                            card_bounds.right() - px(BADGE_SIZE),
                            caption_top + (px(TITLE_HEIGHT) - px(BADGE_SIZE)) / 2.,
                        ),
                        size(px(BADGE_SIZE), px(BADGE_SIZE)),
                    );
                    (
                        Some(BadgeGraphic::Check(badge_bounds)),
                        px(BADGE_SIZE + BADGE_GAP),
                    )
                } else if available > 0 {
                    let badge_bounds = Bounds::new(
                        point(
                            card_bounds.right() - px(BADGE_SIZE),
                            caption_top + (px(TITLE_HEIGHT) - px(BADGE_SIZE)) / 2.,
                        ),
                        size(px(BADGE_SIZE), px(BADGE_SIZE)),
                    );
                    let mut el = half_disc(11., t.icon_muted).into_any_element();
                    prepaint_at(&mut el, badge_bounds, window, cx);
                    (Some(BadgeGraphic::HalfDisc(el)), px(BADGE_SIZE + BADGE_GAP))
                } else {
                    (None, px(0.))
                };

                let title_bounds = Bounds::new(
                    point(card_bounds.left(), caption_top),
                    size(
                        (card_bounds.size.width - badge_reserved).max(px(0.)),
                        px(TITLE_HEIGHT),
                    ),
                );
                let subtitle_top = caption_top + px(TITLE_HEIGHT);
                let year_line = year_line_layout.map(|line| {
                    let y_bounds = Bounds::new(
                        point(card_bounds.right() - line.width, subtitle_top),
                        size(line.width, px(SUBTITLE_HEIGHT)),
                    );
                    (line, y_bounds)
                });
                let year_reserved = year_line
                    .as_ref()
                    .map_or(px(0.), |(line, _)| line.width + px(YEAR_GAP));
                let artist_bounds = Bounds::new(
                    point(card_bounds.left(), subtitle_top),
                    size(
                        (card_bounds.size.width - year_reserved).max(px(0.)),
                        px(SUBTITLE_HEIGHT),
                    ),
                );

                let (hitbox, selected) = if self.scrubbing {
                    (None, false)
                } else {
                    let hb = window.insert_hitbox(card_bounds, HitboxBehavior::Normal);
                    self.frame.hits.borrow_mut().push(CardHit {
                        index,
                        hitbox: hb.clone(),
                    });
                    let page = Page::Album(album.id.clone());
                    let sel =
                        self.panel_page.as_ref() == Some(&page) || self.selection.contains(&page);
                    (Some(hb), sel)
                };

                self.prepared
                    .push(PreparedGridCard::Card(Box::new(PreparedCard {
                        bounds: card_bounds,
                        hitbox,
                        selected,
                        cover_bounds,
                        cover,
                        badge,
                        title_line,
                        title_bounds,
                        artist_line,
                        artist_bounds,
                        year_line,
                    })));
            }
        }
    }

    fn paint(&mut self, _: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        if self.prepared.is_empty() {
            return;
        }
        let t = theme();
        let has_drag = cx.has_active_drag();
        let allow_hover = !has_drag && !window.last_input_was_touch();
        let radius = rems(0.25).to_pixels(window.rem_size());

        if !has_drag {
            for item in &self.prepared {
                if let PreparedGridCard::Card(card) = item
                    && let Some(hb) = &card.hitbox
                {
                    window.set_cursor_style(CursorStyle::PointingHand, hb);
                }
            }
        }

        // Layer 1: selected/hover backgrounds, placeholders, and fallback cover fills.
        window.paint_layer(|window| {
            for item in &self.prepared {
                match item {
                    PreparedGridCard::Placeholder(card_bounds) => {
                        rounded_fill(*card_bounds, radius, t.bg_surface, window);
                    }
                    PreparedGridCard::Card(card) => {
                        let hovered = allow_hover
                            && card.hitbox.as_ref().is_some_and(|hb| hb.is_hovered(window));
                        if hovered {
                            rounded_fill(card.bounds, radius, t.ghost_hover, window);
                        }
                        if card.selected {
                            rounded_fill(
                                card.bounds.dilate(px(SELECTED_DILATE)),
                                radius,
                                t.ghost_selected,
                                window,
                            );
                        }
                        if card.cover.is_none() {
                            rounded_fill(card.cover_bounds, radius, t.artwork_fallback_bg, window);
                        }
                    }
                    PreparedGridCard::Offscreen(..) => {}
                }
            }
        });

        // Layer 2: cover images, fallback notes, badges, and all caption text.
        let styles = self.frame.styles.get().expect("prepaint set card styles");
        let title_color = t.text_primary.into();
        let artist_color = t.text_muted.into();
        let year_color = t.text_faint.into();
        window.paint_layer(|window| {
            for item in &mut self.prepared {
                let card = match item {
                    PreparedGridCard::Card(card) => card,
                    // Outside the grid's content mask, which `UniformGrid`
                    // sets around this paint: uploaded, never drawn.
                    PreparedGridCard::Offscreen(cover_bounds, image) => {
                        paint_cover_image(*cover_bounds, radius, image.clone(), window);
                        continue;
                    }
                    PreparedGridCard::Placeholder(_) => continue,
                };
                if let Some(image) = card.cover.as_ref() {
                    paint_cover_image(card.cover_bounds, radius, image.clone(), window);
                } else {
                    paint_note_glyph(card.cover_bounds, &styles.note, window);
                }
                if let Some(badge) = &mut card.badge {
                    match badge {
                        BadgeGraphic::Check(badge_bounds) => {
                            paint_svg_icon(*badge_bounds, Icon::Check, t.icon_muted, window, cx);
                        }
                        BadgeGraphic::HalfDisc(el) => el.paint(window, cx),
                    }
                }
                paint_truncated_line(
                    &card.title_line,
                    card.title_bounds,
                    title_color,
                    &styles.title_ellipsis,
                    window,
                );
                paint_truncated_line(
                    &card.artist_line,
                    card.artist_bounds,
                    artist_color,
                    &styles.subtitle_ellipsis,
                    window,
                );
                if let Some((line, y_bounds)) = &card.year_line {
                    paint_line(
                        line,
                        y_bounds.origin,
                        y_bounds.size.height,
                        year_color,
                        None,
                        window,
                    );
                }
            }
        });
    }
}
