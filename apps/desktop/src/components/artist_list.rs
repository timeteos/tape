//! Direct-painted artist rows and single-list pointer dispatcher. A click opens
//! an artist, a Ctrl/Cmd- or Shift-click selects it, a right click opens its
//! menu, and it can be dragged onto a tag.

use std::{
    cell::{OnceCell, RefCell},
    collections::HashMap,
    ops::Range,
    rc::Rc,
    sync::Arc,
};

use gpui::prelude::*;
use gpui::{
    App, Bounds, Context, CursorStyle, DispatchPhase, Entity, EntityId, FontWeight, Hitbox,
    HitboxBehavior, LineLayout, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels,
    Point, RenderImage, TextStyle, Window, div, fill, point, px, size,
};
use smallvec::SmallVec;
use tape_app::{ArtistRowViewModel, CatalogViewModel, CollectionFiles, ListingWindow, Page};
use tape_core::ArtistId;

use crate::components::drag::{CollectionDrag, DragPreview, DraggedCollections};
use crate::components::rail::{HIT_WIDTH, Rail};
use crate::components::selectable_text::selectable_text;
use crate::components::track_row::{
    centered_icon, color_hash, load_cover_resource, paint_cover_image, paint_svg_icon,
    paint_truncated_line, rounded_fill, shape,
};
use crate::components::ui::{CoverResourceCache, h_flex};
use crate::components::uniform_list::{DirectListRows, UniformList};
use crate::icons::Icon;
use crate::root::{Selection, Surface, TapeRoot};
use crate::theme::theme;

const ARTIST_ROW_HEIGHT: f32 = 48.;
const ARTIST_ROW_PAD_X: f32 = 12.;
const AVATAR_SIZE: f32 = 32.;
const AVATAR_GAP: f32 = 12.;

struct ArtistRowStyles {
    name: TextStyle,
    ellipsis: Arc<LineLayout>,
}

impl ArtistRowStyles {
    fn new(window: &Window) -> Self {
        let mut name = window.text_style();
        name.font_weight = FontWeight::SEMIBOLD;
        Self {
            ellipsis: shape("…", &name, window),
            name,
        }
    }
}

struct CachedArtistRow {
    name: String,
    line: Arc<LineLayout>,
    last_used: u64,
}

#[derive(Default)]
struct ArtistRowCache {
    style_key: (u32, u32, u32),
    frame: u64,
    rows: HashMap<ArtistId, CachedArtistRow>,
    covers: CoverResourceCache,
}

impl ArtistRowCache {
    const MAX_CACHED_ROWS: usize = 1024;

    fn prepare(&mut self, style_key: (u32, u32, u32)) {
        self.frame = self.frame.wrapping_add(1);
        if self.style_key != style_key {
            self.style_key = style_key;
            self.rows.clear();
            return;
        }
        if self.rows.len() > Self::MAX_CACHED_ROWS {
            let cutoff = self.frame.saturating_sub(64);
            self.rows.retain(|_, row| row.last_used >= cutoff);
            if self.rows.len() > Self::MAX_CACHED_ROWS {
                let tight = self.frame.saturating_sub(2);
                self.rows.retain(|_, row| row.last_used >= tight);
            }
        }
    }
}

struct ArtistPress {
    index: usize,
    page: Page,
    name: String,
    offset: Point<Pixels>,
}

/// Persistent pointer state and cross-frame shaped row cache for `Artists`.
#[derive(Default)]
pub(crate) struct ArtistListInput {
    press: RefCell<Option<ArtistPress>>,
    cache: RefCell<ArtistRowCache>,
}

impl ArtistListInput {
    pub(crate) fn clear(&self) {
        self.press.take();
    }
}

struct ArtistHit {
    index: usize,
    hitbox: Hitbox,
}

struct ArtistListFrame {
    window: ListingWindow<ArtistRowViewModel>,
    input: Rc<ArtistListInput>,
    notify: EntityId,
    hits: RefCell<SmallVec<[ArtistHit; 48]>>,
    styles: OnceCell<ArtistRowStyles>,
}

impl ArtistListFrame {
    fn new(
        window: ListingWindow<ArtistRowViewModel>,
        input: Rc<ArtistListInput>,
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

    fn artist(&self, index: usize) -> Option<&ArtistRowViewModel> {
        self.window.row_at(index)
    }

    fn hit_index(&self, window: &Window) -> Option<(usize, Point<Pixels>)> {
        let hits = self.hits.borrow();
        let first = hits.first()?;
        let y = window.mouse_position().y - first.hitbox.top();
        if y < px(0.) {
            return None;
        }
        let offset = (y / px(ARTIST_ROW_HEIGHT)).floor() as usize;
        let hit = hits.get(offset)?;
        hit.hitbox
            .is_hovered(window)
            .then_some((hit.index, hit.hitbox.origin))
    }

    fn configure_list(self: &Rc<Self>, list: UniformList, root: Entity<TapeRoot>) -> UniformList {
        let frame = self.clone();
        let drag_root = root.clone();
        let external_root = root.clone();
        let input = self.input.clone();
        list.on_drag(DraggedCollections::default(), move |dragged, _, _, cx| {
            let Some(press) = input.press.borrow_mut().take() else {
                return DragPreview::new(&"".into(), cx);
            };
            let drag = {
                let root = drag_root.read(cx);
                CollectionDrag::of(&root.selection, &press.page, &press.name)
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
        list_hitbox: &Hitbox,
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

        let list = list_hitbox.clone();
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
                if event.button == MouseButton::Left && list.is_hovered(window) {
                    cx.stop_propagation();
                }
                return;
            };
            let Some(artist) = frame.artist(index) else {
                return;
            };
            let page = Page::Artist(artist.id.clone());
            match event.button {
                MouseButton::Left => {
                    frame.input.press.replace(Some(ArtistPress {
                        index,
                        page,
                        name: artist.name.clone(),
                        offset: origin - list.origin,
                    }));
                }
                MouseButton::Right => {
                    let name = artist.name.clone();
                    let files: CollectionFiles = artist.files;
                    down_root.update(cx, |root, cx| {
                        root.open_collection_menu(&page, &name, files, event.position, window, cx);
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
                root.collection_clicked(press.index, press.page, &press.name, event.modifiers, cx);
            });
        });
    }
}

struct PreparedArtistRow {
    bounds: Bounds<Pixels>,
    hitbox: Option<Hitbox>,
    selected: bool,
    avatar_bounds: Bounds<Pixels>,
    avatar: Option<Arc<RenderImage>>,
    line: Arc<LineLayout>,
    text_bounds: Bounds<Pixels>,
    badge: Option<gpui::AnyElement>,
}

enum PreparedArtistItem {
    Placeholder(Bounds<Pixels>),
    Row(PreparedArtistRow),
}

struct DirectArtistRows {
    frame: Rc<ArtistListFrame>,
    panel_page: Option<Page>,
    selection: Selection,
    scrubbing: bool,
    prepared: SmallVec<[PreparedArtistItem; 48]>,
}

impl DirectListRows for DirectArtistRows {
    fn prepaint_range(
        &mut self,
        range: Range<usize>,
        bounds: Bounds<Pixels>,
        inset: Pixels,
        item_height: Pixels,
        scroll_offset_y: Pixels,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.prepared.clear();
        self.frame.hits.borrow_mut().clear();

        let row_width = (bounds.size.width - inset * 2.).max(px(0.));
        let styles = self
            .frame
            .styles
            .get_or_init(|| ArtistRowStyles::new(window));
        let t = theme();
        let style_key = (
            window.rem_size().as_f32().to_bits(),
            window.scale_factor().to_bits(),
            color_hash(t.text_primary),
        );
        self.frame.input.cache.borrow_mut().prepare(style_key);

        let text_left = ARTIST_ROW_PAD_X + AVATAR_SIZE + AVATAR_GAP;

        for index in range {
            let row_bounds = Bounds::new(
                point(
                    bounds.origin.x + inset,
                    bounds.origin.y + item_height * index as f32 + scroll_offset_y,
                ),
                size(row_width, item_height),
            );
            let visible = bounds.intersect(&row_bounds);
            let Some(artist) = self.frame.artist(index) else {
                if !visible.is_empty() {
                    self.prepared
                        .push(PreparedArtistItem::Placeholder(row_bounds));
                }
                continue;
            };

            if visible.is_empty() {
                let avatar = self
                    .frame
                    .input
                    .cache
                    .borrow_mut()
                    .covers
                    .resolve_for_window(artist.artwork.as_ref(), AVATAR_SIZE, window);
                if let Some(res) = avatar.as_ref() {
                    let _ = window.use_asset::<gpui::ImgResourceLoader>(res, cx);
                }
                continue;
            }

            let (line, avatar_res) = {
                let mut cache = self.frame.input.cache.borrow_mut();
                let avatar =
                    cache
                        .covers
                        .resolve_for_window(artist.artwork.as_ref(), AVATAR_SIZE, window);
                let frame = cache.frame;
                let line = if let Some(cached) = cache
                    .rows
                    .get_mut(&artist.id)
                    .filter(|r| r.name == artist.name)
                {
                    cached.last_used = frame;
                    cached.line.clone()
                } else {
                    let line = shape(&artist.name, &styles.name, window);
                    cache.rows.insert(
                        artist.id.clone(),
                        CachedArtistRow {
                            name: artist.name.clone(),
                            line: line.clone(),
                            last_used: frame,
                        },
                    );
                    line
                };
                (line, avatar)
            };

            let avatar_top = row_bounds.top() + (row_bounds.size.height - px(AVATAR_SIZE)) / 2.;
            let avatar_bounds = Bounds::new(
                point(row_bounds.left() + px(ARTIST_ROW_PAD_X), avatar_top),
                size(px(AVATAR_SIZE), px(AVATAR_SIZE)),
            );
            let avatar = if self.scrubbing {
                None
            } else {
                load_cover_resource(avatar_res.as_ref(), window, cx)
            };
            let available = self
                .frame
                .window
                .metadata
                .availability
                .as_ref()
                .map_or(artist.files.local, |reports| {
                    reports.artists.get(&artist.id).copied().unwrap_or_default()
                });
            let mut badge =
                crate::components::downloads::collection_badge(available, artist.files.tracks);
            let reserved = if let Some(el) = &mut badge {
                let bounds = Bounds::new(
                    point(
                        row_bounds.right() - px(ARTIST_ROW_PAD_X + 14.),
                        row_bounds.center().y - px(7.),
                    ),
                    size(px(14.), px(14.)),
                );
                crate::components::track_row::prepaint_at(el, bounds, window, cx);
                22.
            } else {
                0.
            };
            let text_bounds = Bounds::new(
                point(row_bounds.left() + px(text_left), row_bounds.top()),
                size(
                    (row_bounds.size.width - px(text_left + ARTIST_ROW_PAD_X + reserved))
                        .max(px(0.)),
                    row_bounds.size.height - px(1.),
                ),
            );

            let (hitbox, selected) = if self.scrubbing {
                (None, false)
            } else {
                let hb = window.insert_hitbox(row_bounds, HitboxBehavior::Normal);
                self.frame.hits.borrow_mut().push(ArtistHit {
                    index,
                    hitbox: hb.clone(),
                });
                let page = Page::Artist(artist.id.clone());
                let sel = self.panel_page.as_ref() == Some(&page) || self.selection.contains(&page);
                (Some(hb), sel)
            };

            self.prepared
                .push(PreparedArtistItem::Row(PreparedArtistRow {
                    bounds: row_bounds,
                    hitbox,
                    selected,
                    avatar_bounds,
                    avatar,
                    line,
                    text_bounds,
                    badge,
                }));
        }
    }

    fn paint(&mut self, _: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        if self.prepared.is_empty() {
            return;
        }
        let t = theme();
        let has_drag = cx.has_active_drag();
        let allow_hover = !has_drag && !window.last_input_was_touch();
        let avatar_radius = px(AVATAR_SIZE / 2.);

        if !has_drag {
            for item in &self.prepared {
                if let PreparedArtistItem::Row(row) = item
                    && let Some(hb) = &row.hitbox
                {
                    window.set_cursor_style(CursorStyle::PointingHand, hb);
                }
            }
        }

        // Layer 1: row backgrounds, dividers, and fallback avatar circles.
        window.paint_layer(|window| {
            for item in &self.prepared {
                match item {
                    PreparedArtistItem::Placeholder(row_bounds) => {
                        window.paint_quad(fill(
                            Bounds::new(
                                point(row_bounds.left(), row_bounds.bottom() - px(1.)),
                                size(row_bounds.size.width, px(1.)),
                            ),
                            t.border,
                        ));
                    }
                    PreparedArtistItem::Row(row) => {
                        let hovered = allow_hover
                            && row.hitbox.as_ref().is_some_and(|hb| hb.is_hovered(window));
                        if row.selected || hovered {
                            window.paint_quad(fill(
                                row.bounds,
                                if row.selected {
                                    t.ghost_selected
                                } else {
                                    t.track_bg_hover
                                },
                            ));
                        }
                        window.paint_quad(fill(
                            Bounds::new(
                                point(row.bounds.left(), row.bounds.bottom() - px(1.)),
                                size(row.bounds.size.width, px(1.)),
                            ),
                            t.border,
                        ));
                        if row.avatar.is_none() {
                            rounded_fill(row.avatar_bounds, avatar_radius, t.bg_muted, window);
                        }
                    }
                }
            }
        });

        // Layer 2: avatar images or person icons, and artist names.
        let styles = self.frame.styles.get().expect("prepaint set artist styles");
        let name_color = styles.name.color;
        window.paint_layer(|window| {
            for item in &mut self.prepared {
                let PreparedArtistItem::Row(row) = item else {
                    continue;
                };
                if let Some(image) = row.avatar.as_ref() {
                    paint_cover_image(row.avatar_bounds, avatar_radius, image.clone(), window);
                } else if !self.scrubbing {
                    paint_svg_icon(
                        centered_icon(row.avatar_bounds, px(16.)),
                        Icon::Person,
                        t.icon_muted,
                        window,
                        cx,
                    );
                }
                if let Some(badge) = &mut row.badge {
                    badge.paint(window, cx);
                }
                paint_truncated_line(
                    &row.line,
                    row.text_bounds,
                    name_color,
                    &styles.ellipsis,
                    window,
                );
            }
        });
    }
}

impl TapeRoot {
    pub(crate) fn render_artist_list(
        &self,
        input: Rc<ArtistListInput>,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let t = theme();
        let CatalogViewModel::Artists(data) = &self.catalog_view else {
            return div().into_any_element();
        };

        let window = &data.window;
        if window.metadata.total_count == 0 {
            return h_flex()
                .flex_1()
                .p(px(12.))
                .justify_center()
                .text_color(t.text_muted)
                .child(selectable_text("artist-list-empty", "No artists found."))
                .into_any_element();
        }

        let notify_id = self.surfaces.id(Surface::Catalog);
        let entity = cx.entity().clone();
        let window_entity = entity.clone();
        let side = self.settings.rail_side;
        let scrubbing = self.rails.artists.is_scrubbing();
        let frame = Rc::new(ArtistListFrame::new(window.clone(), input, notify_id));
        let rows = DirectArtistRows {
            frame: frame.clone(),
            panel_page: self.side_panel_page(),
            selection: self.selection.clone(),
            scrubbing,
            prepared: SmallVec::new(),
        };
        let list = UniformList::direct(
            "artist-list-scroll",
            window.metadata.total_count,
            px(ARTIST_ROW_HEIGHT),
            self.scroll.artists.clone(),
            rows,
        )
        .inset(HIT_WIDTH)
        .on_visible_range(move |visible, _window, cx| {
            window_entity.update(cx, |this, cx| this.request_rows(visible, cx));
        });
        let list = if scrubbing {
            list
        } else {
            frame.configure_list(list, entity)
        };

        div()
            .flex_1()
            .relative()
            .overflow_hidden()
            .child(list)
            .child(
                Rail {
                    side,
                    scroll: &self.scroll.artists,
                    state: &self.rails.artists,
                    notify_id,
                    rail: &window.metadata.rail,
                    total: window.metadata.total_count,
                }
                .render(),
            )
            .into_any_element()
    }
}
