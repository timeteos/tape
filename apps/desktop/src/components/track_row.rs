//! Direct-painted catalog track rows: share one column layout, route pointer
//! input through the visible list, paint artwork and static icons directly
//! without child elements, and batch all visible rows into two scene layers.

use std::{
    borrow::Cow,
    cell::{Cell, OnceCell, RefCell},
    fmt::Arguments,
    io::{Cursor, Write},
    ops::Range,
    rc::Rc,
    sync::Arc,
    time::Instant,
};

use gpui::prelude::*;
use gpui::{
    AnyElement, App, AvailableSpace, Bounds, ContentMask, CursorStyle, Entity, EntityId, Hitbox,
    HitboxBehavior, Hsla, LineLayout, ObjectFit, Pixels, Point, RenderImage, Resource, Rgba,
    SharedString, TextRun, TextStyle, TransformationMatrix, Window, canvas, fill,
    linear_color_stop, linear_gradient, point, px, rems, size,
};
use smallvec::SmallVec;
use tape_app::{FileStatus as TrackFile, ListingWindow, TrackRowViewModel};
use tape_core::TrackId;

use super::{
    file_status::{FileStatus, file_status, scrub_static_icon},
    now_playing::NowPlaying,
    sort_header::{
        ARTWORK_WIDTH, COLUMN_GAP, STATUS_WIDTH, TEXT_COLUMNS, TrackColumnLayout,
        TrackColumnsForFrame,
    },
    uniform_list::DirectListRows,
};
use crate::{
    assets::MONO_FONT_FAMILY,
    helpers::{duration_parts, format_bytes},
    icons::Icon,
    root::TapeRoot,
    theme::theme,
};

mod input;
pub(crate) use input::TrackListInput;
use input::{CachedTrackRow, Hover, SubZone};

const REVEAL_GAP: Pixels = px(16.);
const REVEAL_FADE: Pixels = px(32.);

struct RowHit {
    index: usize,
    hitbox: Hitbox,
    status: Bounds<Pixels>,
    tags: Bounds<Pixels>,
    reveal: [Option<Bounds<Pixels>>; 3],
    file_acts: bool,
}

impl RowHit {
    fn hover(&self, position: Point<Pixels>) -> Hover {
        Hover {
            row: self.index,
            cell: self
                .reveal
                .iter()
                .position(|cell| cell.is_some_and(|bounds| bounds.contains(&position))),
            zone: if self.status.contains(&position) {
                SubZone::File
            } else if self.tags.contains(&position) {
                SubZone::Tags
            } else {
                SubZone::Body
            },
        }
    }

    fn click_zone(&self, position: Point<Pixels>) -> SubZone {
        match self.hover(position).zone {
            SubZone::File if !self.file_acts => SubZone::Body,
            zone => zone,
        }
    }
}

pub(crate) struct TrackListFrame {
    window: ListingWindow<TrackRowViewModel>,
    height: Pixels,
    input: Rc<TrackListInput>,
    notify: EntityId,
    hits: RefCell<SmallVec<[RowHit; 64]>>,
    text: OnceCell<RowTextStyles>,
    // The target and whether the insertion line is under the target.
    landing: Cell<Option<(usize, bool)>>,
}

impl TrackListFrame {
    pub(crate) fn new(
        window: ListingWindow<TrackRowViewModel>,
        height: Pixels,
        input: Rc<TrackListInput>,
        notify: EntityId,
    ) -> Self {
        Self {
            window,
            height,
            input,
            notify,
            hits: RefCell::default(),
            text: OnceCell::new(),
            landing: Cell::new(None),
        }
    }

    pub(crate) fn track(&self, index: usize) -> Option<&TrackRowViewModel> {
        self.window.row_at(index)
    }
}

enum IndicatorGraphic {
    Empty,
    Static {
        icon: Icon,
        color: Rgba,
        bounds: Bounds<Pixels>,
    },
    Element(AnyElement),
}

struct PreparedRow {
    index: usize,
    bounds: Bounds<Pixels>,
    hitbox: Option<Hitbox>,
    selected: bool,
    picker_open: bool,
    file_acts: bool,
    is_local: bool,
    cells: [Option<TextCell>; TEXT_COLUMNS],
    artwork_bounds: Bounds<Pixels>,
    artwork: Option<Arc<RenderImage>>,
    status_bounds: Bounds<Pixels>,
    indicator: IndicatorGraphic,
    cancel: Option<IndicatorGraphic>,
    tag_bounds: Option<Bounds<Pixels>>,
}

enum PreparedTrackRow {
    Placeholder(Bounds<Pixels>),
    Row(Box<PreparedRow>),
}

/// Direct-painted virtual rows for the catalog Tracks and Tag listings.
pub(crate) struct DirectTrackRows {
    frame: Rc<TrackListFrame>,
    columns: Rc<TrackColumnsForFrame>,
    root: Entity<TapeRoot>,
    playing: Option<(TrackId, NowPlaying)>,
    scrubbing: bool,
    providing_devices: Rc<[String]>,
    prepared: SmallVec<[PreparedTrackRow; 64]>,
}

impl DirectTrackRows {
    pub(crate) fn new(
        frame: Rc<TrackListFrame>,
        columns: Rc<TrackColumnsForFrame>,
        root: Entity<TapeRoot>,
        playing: Option<(TrackId, NowPlaying)>,
        scrubbing: bool,
        providing_devices: Rc<[String]>,
    ) -> Self {
        Self {
            frame,
            columns,
            root,
            playing,
            scrubbing,
            providing_devices,
            prepared: SmallVec::new(),
        }
    }
}

impl DirectListRows for DirectTrackRows {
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
        let layout = self.columns.at_width(row_width);
        let text_style = self.frame.text.get_or_init(|| RowTextStyles::new(window));
        let t = theme();
        let style_key = (
            window.rem_size().as_f32().to_bits(),
            window.scale_factor().to_bits(),
            color_hash(t.text_primary),
        );
        self.frame.input.row_cache.borrow_mut().prepare(style_key);
        let col_mask = (0..TEXT_COLUMNS).fold(0u16, |mask, i| {
            mask | if layout.text[i].is_some() { 1 << i } else { 0 }
        });

        let position = window.mouse_position();
        let has_drag = cx.has_active_drag();
        let artwork_size = ARTWORK_WIDTH.min((item_height - px(8.)).max(px(0.)));
        let now = Instant::now();
        let mut visible_start = usize::MAX;
        let mut visible_end = 0usize;

        for index in range {
            let row_bounds = Bounds::new(
                point(
                    bounds.origin.x + inset,
                    bounds.origin.y + item_height * index as f32 + scroll_offset_y,
                ),
                size(row_width, item_height),
            );
            let visible = bounds.intersect(&row_bounds);
            let Some(track) = self.frame.track(index) else {
                if !visible.is_empty() {
                    self.prepared
                        .push(PreparedTrackRow::Placeholder(row_bounds));
                }
                continue;
            };

            // Pre-warm cover image for overscan rows without shaping text or hitboxes.
            if visible.is_empty() {
                let cover = self.frame.input.row_cache.borrow_mut().resolve_cover(
                    track.artwork.as_ref(),
                    artwork_size.as_f32(),
                    window,
                );
                if let Some(res) = cover.as_ref() {
                    let _ = window.use_asset::<gpui::ImgResourceLoader>(res, cx);
                }
                continue;
            }

            let inner = Bounds::new(
                row_bounds.origin,
                size(row_bounds.size.width, row_bounds.size.height - px(1.)),
            );
            let row_x = row_bounds.left();
            let status_bounds = centered_square(inner, row_x + layout.leading.x, STATUS_WIDTH);
            let artwork_bounds = centered_square(
                inner,
                status_bounds.right() + COLUMN_GAP + (ARTWORK_WIDTH - artwork_size) / 2.,
                artwork_size,
            );

            // Look up or populate cached shaped text lines; always resolve cover
            // from the track's live artwork path so arrival/changes take effect immediately.
            let (lines, cover_res) = {
                let mut cache = self.frame.input.row_cache.borrow_mut();
                let cover =
                    cache.resolve_cover(track.artwork.as_ref(), artwork_size.as_f32(), window);
                let lines = if let Some(lines) = cache.get(track, col_mask) {
                    lines
                } else {
                    let lines = shape_track_lines(track, col_mask, text_style, &mut cache, window);
                    cache.insert(
                        track.id.clone(),
                        CachedTrackRow {
                            col_mask,
                            title: track.title.clone(),
                            album: track.album.clone(),
                            artist: track.artist.clone(),
                            year: track.year,
                            track_number: track.track_number,
                            listen_count: track.listen_count,
                            rating: track.rating,
                            size_bytes: track.size_bytes,
                            duration_ms: track.duration_ms,
                            lines: lines.clone(),
                            last_used: 0,
                        },
                    );
                    lines
                };
                (lines, cover)
            };

            let preview = self
                .frame
                .window
                .metadata
                .availability
                .as_ref()
                .map(|reports| track.blob.is_some_and(|id| reports.blobs.contains(&id)));
            let is_local = preview.unwrap_or(matches!(track.file, TrackFile::Local(_)));
            let cells = build_cells(&lines, layout, inner, is_local, text_style);
            let artwork = load_cover_resource(cover_res.as_ref(), window, cx);
            let playing = self
                .playing
                .as_ref()
                .filter(|(id, _)| *id == track.id)
                .map(|(_, mark)| *mark);

            let preview_icon = |present| {
                if present {
                    IndicatorGraphic::Static {
                        icon: Icon::Check,
                        color: theme().icon_muted,
                        bounds: centered_icon(status_bounds, px(14.)),
                    }
                } else {
                    IndicatorGraphic::Empty
                }
            };
            if self.scrubbing {
                let indicator = match playing {
                    Some(mark) => {
                        let (icon, color, sz) = mark.static_icon();
                        IndicatorGraphic::Static {
                            icon,
                            color,
                            bounds: centered_icon(status_bounds, px(sz)),
                        }
                    }
                    None if preview.is_some() => preview_icon(is_local),
                    None => match scrub_static_icon(track, &self.providing_devices) {
                        Ok((icon, color, sz)) => IndicatorGraphic::Static {
                            icon,
                            color,
                            bounds: centered_icon(status_bounds, px(sz)),
                        },
                        Err((mut el, sz)) => {
                            prepaint_at(&mut el, centered_icon(status_bounds, px(sz)), window, cx);
                            IndicatorGraphic::Element(el)
                        }
                    },
                };
                self.prepared
                    .push(PreparedTrackRow::Row(Box::new(PreparedRow {
                        index,
                        bounds: row_bounds,
                        hitbox: None,
                        selected: false,
                        picker_open: false,
                        file_acts: false,
                        is_local,
                        cells,
                        artwork_bounds,
                        artwork,
                        status_bounds,
                        indicator,
                        cancel: None,
                        tag_bounds: None,
                    })));
                continue;
            }

            visible_start = visible_start.min(index);
            visible_end = visible_end.max(index + 1);

            let (status, selected, picker_open) = {
                let root = self.root.read(cx);
                (
                    file_status(track, &root.library_info_view.devices, &root.downloads_view),
                    root.selection.contains_track(&track.id, false),
                    root.tag_picker_on(&track.id),
                )
            };
            let file_acts = preview.is_none() && playing.is_none() && status.acts();
            let hitbox = window.insert_hitbox(row_bounds, HitboxBehavior::Normal);

            let tag_size = layout
                .tags
                .width
                .min((inner.size.height - px(8.)).max(px(0.)));
            let tag_bounds = Bounds::new(
                point(row_x + layout.tags.x, inner.center().y - tag_size / 2.),
                size(layout.tags.width, tag_size),
            );
            let reveal = std::array::from_fn(|i| {
                cells[i]
                    .as_ref()
                    .filter(|cell| cell.line.width > cell.bounds.size.width)
                    .map(|cell| cell.bounds)
            });

            if visible.contains(&position) && !has_drag {
                if let Some(cell) = (0..3).find_map(|i| {
                    reveal[i]
                        .filter(|b| b.contains(&position))
                        .and(cells[i].as_ref())
                }) {
                    let mut overlay = reveal_line(cell, hitbox.clone()).into_any_element();
                    overlay.layout_as_root(AvailableSpace::min_size(), window, cx);
                    window.defer_draw(
                        overlay,
                        cell.bounds.origin,
                        0,
                        Some(ContentMask { bounds: visible }),
                    );
                }
                if preview.is_none() && playing.is_none() {
                    self.frame.input.prepaint_tooltip(
                        &track.id,
                        status_bounds.intersect(&visible),
                        hitbox.clone(),
                        &status,
                        window,
                        cx,
                    );
                }
            }

            let indicator = if let Some(mark) = playing {
                let (icon, color, sz) = mark.static_icon();
                IndicatorGraphic::Static {
                    icon,
                    color,
                    bounds: centered_icon(status_bounds, px(sz)),
                }
            } else if let Some(present) = preview {
                preview_icon(present)
            } else {
                let completing = self.frame.input.check_completing(
                    index,
                    track.blob,
                    status == FileStatus::Local,
                    status.is_downloading_or_done(),
                    now,
                );
                if completing {
                    let (mut el, sz) =
                        FileStatus::completion_indicator(("track-status", index).into());
                    prepaint_at(&mut el, centered_icon(status_bounds, px(sz)), window, cx);
                    IndicatorGraphic::Element(el)
                } else if let Some((icon, color, sz)) = status.static_icon(false) {
                    IndicatorGraphic::Static {
                        icon,
                        color,
                        bounds: centered_icon(status_bounds, px(sz)),
                    }
                } else {
                    let (mut el, sz) = status.indicator(("track-status", index).into(), false);
                    prepaint_at(&mut el, centered_icon(status_bounds, px(sz)), window, cx);
                    IndicatorGraphic::Element(el)
                }
            };

            let cancel = (preview.is_none()
                && status.is_transferring()
                && status_bounds.contains(&position))
            .then(|| {
                if let Some((icon, color, sz)) = status.static_icon(true) {
                    IndicatorGraphic::Static {
                        icon,
                        color,
                        bounds: centered_icon(status_bounds, px(sz)),
                    }
                } else {
                    let (mut el, sz) = status.indicator(("track-status", index).into(), true);
                    prepaint_at(&mut el, centered_icon(status_bounds, px(sz)), window, cx);
                    IndicatorGraphic::Element(el)
                }
            });

            self.frame.hits.borrow_mut().push(RowHit {
                index,
                hitbox: hitbox.clone(),
                status: status_bounds,
                tags: tag_bounds,
                reveal,
                file_acts,
            });
            self.prepared
                .push(PreparedTrackRow::Row(Box::new(PreparedRow {
                    index,
                    bounds: row_bounds,
                    hitbox: Some(hitbox),
                    selected,
                    picker_open,
                    file_acts,
                    is_local,
                    cells,
                    artwork_bounds,
                    artwork,
                    status_bounds,
                    indicator,
                    cancel,
                    tag_bounds: Some(tag_bounds),
                })));
        }
        let visible_indices = if visible_start < visible_end {
            visible_start..visible_end
        } else {
            0..0
        };
        self.frame.input.prune_seen_downloads(visible_indices);
    }

    fn paint(&mut self, _: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        if self.prepared.is_empty() {
            return;
        }
        let t = theme();
        let has_drag = cx.has_active_drag();
        let allow_hover = !has_drag && !window.last_input_was_touch();
        let mouse_pos = window.mouse_position();
        let rem = window.rem_size();
        let radius_sm = rems(0.25).to_pixels(rem);
        let radius_status = rems(0.125).to_pixels(rem);
        let radius_tag = rems(0.375).to_pixels(rem);
        let landing = self.frame.landing.get();

        // Set pointer cursor for visible interactive rows.
        if !has_drag {
            for item in &self.prepared {
                if let PreparedTrackRow::Row(row) = item
                    && let Some(hitbox) = &row.hitbox
                {
                    window.set_cursor_style(CursorStyle::PointingHand, hitbox);
                }
            }
        }

        // Layer 1: all row backgrounds, dividers, hover/tag pills, and note artwork backgrounds.
        window.paint_layer(|window| {
            for item in &self.prepared {
                match item {
                    PreparedTrackRow::Placeholder(row_bounds) => {
                        window.paint_quad(fill(
                            Bounds::new(
                                point(row_bounds.left(), row_bounds.bottom() - px(1.)),
                                size(row_bounds.size.width, px(1.)),
                            ),
                            t.border,
                        ));
                    }
                    PreparedTrackRow::Row(row) => {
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
                        let row_landing = landing.filter(|(idx, _)| *idx == row.index);
                        let (y, height, color) = match row_landing {
                            Some((_, false)) => (row.bounds.top(), px(2.), t.accent),
                            Some((_, true)) => (row.bounds.bottom() - px(2.), px(2.), t.accent),
                            None => (row.bounds.bottom() - px(1.), px(1.), t.border),
                        };
                        window.paint_quad(fill(
                            Bounds::new(
                                point(row.bounds.left(), y),
                                size(row.bounds.size.width, height),
                            ),
                            color,
                        ));
                        if hovered && row.file_acts && row.status_bounds.contains(&mouse_pos) {
                            rounded_fill(row.status_bounds, radius_status, t.ghost_hover, window);
                        }
                        if let Some(tag_bounds) = row.tag_bounds {
                            let tags_hovered = hovered && tag_bounds.contains(&mouse_pos);
                            let tag_color = if row.picker_open {
                                t.bg_active
                            } else if tags_hovered {
                                t.bg_muted
                            } else {
                                t.bg_base
                            };
                            rounded_fill(tag_bounds, radius_tag, tag_color, window);
                        }
                        if row.artwork.is_none() {
                            rounded_fill(
                                row.artwork_bounds,
                                radius_sm,
                                t.artwork_fallback_bg,
                                window,
                            );
                        }
                    }
                }
            }
        });

        // Layer 2: all text glyphs, cover images, status icons, and tag icons.
        let text = self.frame.text.get().expect("prepaint set the text style");
        window.paint_layer(|window| {
            for item in &mut self.prepared {
                let PreparedTrackRow::Row(row) = item else {
                    continue;
                };
                let hovered =
                    allow_hover && row.hitbox.as_ref().is_some_and(|hb| hb.is_hovered(window));
                let status_hovered = hovered && row.status_bounds.contains(&mouse_pos);

                for (col_idx, cell) in row.cells.iter().enumerate() {
                    if let Some(cell) = cell {
                        cell.paint(&text.ellipsis[usize::from(col_idx >= 3)], window);
                    }
                }
                if let Some(image) = row.artwork.as_ref() {
                    paint_cover_image(row.artwork_bounds, radius_sm, image.clone(), window);
                } else {
                    paint_note_glyph(row.artwork_bounds, &text.note, window);
                }
                if let Some(cancel) = row.cancel.as_mut().filter(|_| status_hovered) {
                    paint_indicator(cancel, window, cx);
                } else {
                    paint_indicator(&mut row.indicator, window, cx);
                }
                if let Some(tag_bounds) = row.tag_bounds {
                    paint_svg_icon(
                        centered_icon(tag_bounds, px(14.)),
                        Icon::Hash,
                        t.text_primary,
                        window,
                        cx,
                    );
                }
                let _ = row.is_local;
            }
        });
    }
}

fn paint_indicator(indicator: &mut IndicatorGraphic, window: &mut Window, cx: &mut App) {
    match indicator {
        IndicatorGraphic::Empty => {}
        IndicatorGraphic::Static {
            icon,
            color,
            bounds,
        } => paint_svg_icon(*bounds, *icon, *color, window, cx),
        IndicatorGraphic::Element(el) => el.paint(window, cx),
    }
}

struct TextCell {
    bounds: Bounds<Pixels>,
    line: Arc<LineLayout>,
    color: Hsla,
}

struct RowTextStyles {
    sans: TextStyle,
    mono: TextStyle,
    ellipsis: [Arc<LineLayout>; 2],
    note: Arc<LineLayout>,
}

impl RowTextStyles {
    fn new(window: &Window) -> Self {
        let sans = window.text_style();
        let mut mono = sans.clone();
        mono.font_family = MONO_FONT_FAMILY.into();
        let ellipsis = [shape("…", &sans, window), shape("…", &mono, window)];
        let mut note_style = sans.clone();
        note_style.font_size = rems(0.75).into();
        Self {
            sans,
            mono,
            ellipsis,
            note: shape("♪", &note_style, window),
        }
    }
}

pub(crate) fn color_hash(c: Rgba) -> u32 {
    c.r.to_bits() ^ c.g.to_bits().rotate_left(7) ^ c.b.to_bits().rotate_left(15)
}

pub(crate) fn load_cover_resource(
    resource: Option<&Resource>,
    window: &mut Window,
    cx: &mut App,
) -> Option<Arc<RenderImage>> {
    let resource = resource?;
    match window.use_asset::<gpui::ImgResourceLoader>(resource, cx) {
        Some(Ok(data)) if data.frame_count() > 0 => Some(data),
        _ => None,
    }
}

pub(crate) fn paint_cover_image(
    bounds: Bounds<Pixels>,
    radius: Pixels,
    data: Arc<RenderImage>,
    window: &mut Window,
) {
    let image_bounds = ObjectFit::Cover.get_bounds(bounds, data.size(0));
    let _ = window.paint_image(bounds, image_bounds, radius.into(), data, 0, false);
}

pub(crate) fn paint_svg_icon(
    bounds: Bounds<Pixels>,
    icon: Icon,
    color: Rgba,
    window: &mut Window,
    cx: &App,
) {
    let _ = window.paint_svg(
        bounds,
        SharedString::new_static(icon.asset_path()),
        None,
        TransformationMatrix::unit(),
        color.into(),
        cx,
    );
}

pub(crate) fn shape(text: &str, style: &TextStyle, window: &Window) -> Arc<LineLayout> {
    let text = if text.contains(['\n', '\r']) {
        Cow::Owned(text.replace(['\n', '\r'], " "))
    } else {
        Cow::Borrowed(text)
    };
    // This is the cache used by shape_line. We use its undecorated layout
    // directly so every column can share the same scene layer and borrow text.
    let run: TextRun = style.to_run(text.len());
    window.text_system().layout_line(
        text.as_ref(),
        style.font_size.to_pixels(window.rem_size()),
        &[run],
        None,
    )
}

fn shape_track_lines(
    track: &TrackRowViewModel,
    col_mask: u16,
    styles: &RowTextStyles,
    cache: &mut input::TrackRowCache,
    window: &Window,
) -> [Option<Arc<LineLayout>>; TEXT_COLUMNS] {
    std::array::from_fn(|index| {
        if col_mask & (1 << index) == 0 {
            return None;
        }
        let mut buffer = [0; 32];
        let text = match index {
            0 => track.title.as_str(),
            1 => track.album.as_deref()?,
            2 => track.artist.as_str(),
            3 => format_number(&mut buffer, format_args!("{}", track.year?)),
            4 => format_number(&mut buffer, format_args!("{}", track.track_number?)),
            5 => format_number(&mut buffer, format_args!("{}", track.listen_count)),
            6 => format_number(&mut buffer, format_args!("{}", track.rating?)),
            7 => format_number(
                &mut buffer,
                format_args!("{}", format_bytes(track.size_bytes?)),
            ),
            _ => match track.duration_ms {
                Some(duration) => {
                    let (minutes, seconds) = duration_parts(duration / 1_000);
                    format_number(&mut buffer, format_args!("{minutes:02}:{seconds:02}"))
                }
                None => "--:--",
            },
        };
        if text.is_empty() {
            return None;
        }
        if index == 0 {
            Some(shape(text, &styles.sans, window))
        } else {
            let mono = index >= 3;
            let style = if mono { &styles.mono } else { &styles.sans };
            Some(cache.shape_shared(mono, text, style, window))
        }
    })
}

fn build_cells(
    lines: &[Option<Arc<LineLayout>>; TEXT_COLUMNS],
    layout: TrackColumnLayout,
    row: Bounds<Pixels>,
    is_local: bool,
    styles: &RowTextStyles,
) -> [Option<TextCell>; TEXT_COLUMNS] {
    let t = theme();
    let main_color = if is_local {
        styles.sans.color
    } else {
        t.text_muted.into()
    };
    let muted_color: Hsla = t.text_muted.into();
    std::array::from_fn(|index| {
        let col = layout.text[index]?;
        if col.width <= px(0.) {
            return None;
        }
        let line = lines[index].as_ref()?.clone();
        let color = if matches!(index, 3..=7) {
            muted_color
        } else {
            main_color
        };
        Some(TextCell {
            bounds: Bounds::new(
                point(row.left() + col.x, row.top()),
                size(col.width, row.size.height),
            ),
            line,
            color,
        })
    })
}

fn format_number<'a>(buffer: &'a mut [u8; 32], args: Arguments<'_>) -> &'a str {
    let mut cursor = Cursor::new(buffer.as_mut_slice());
    cursor
        .write_fmt(args)
        .expect("numeric metadata fits in 32 bytes");
    let len = cursor.position() as usize;
    std::str::from_utf8(&cursor.into_inner()[..len]).expect("formatted numbers are ASCII")
}

impl TextCell {
    fn paint(&self, ellipsis: &LineLayout, window: &mut Window) {
        paint_truncated_line(&self.line, self.bounds, self.color, ellipsis, window);
    }
}

pub(crate) fn paint_truncated_line(
    line: &LineLayout,
    bounds: Bounds<Pixels>,
    color: Hsla,
    ellipsis: &LineLayout,
    window: &mut Window,
) {
    let width = bounds.size.width;
    if line.width <= width {
        paint_line(line, bounds.origin, bounds.size.height, color, None, window);
    } else if ellipsis.width <= width {
        let available = width - ellipsis.width;
        // Cut at the start of the next visual glyph cluster. Using visual
        // positions also works when glyph indices run backwards (RTL).
        let mut end = px(0.);
        let mut cut = 0;
        let mut cluster = None;
        for (index, glyph) in line.runs.iter().flat_map(|run| &run.glyphs).enumerate() {
            if cluster != Some(glyph.index) {
                if glyph.position.x > available {
                    break;
                }
                cluster = Some(glyph.index);
                end = glyph.position.x.max(px(0.));
                cut = index;
            }
        }
        let origin = bounds.origin;
        let height = bounds.size.height;
        if cut > 0 {
            paint_line(line, origin, height, color, Some(cut), window);
        }
        paint_line(
            ellipsis,
            origin + point(end, px(0.)),
            height,
            color,
            None,
            window,
        );
    }
}

/// GPUI's baseline formula for an undecorated, unwrapped, left-aligned line.
/// Here the caller owns the layer and can omit complete clusters past a cut.
pub(crate) fn paint_line(
    line: &LineLayout,
    origin: Point<Pixels>,
    height: Pixels,
    color: Hsla,
    limit: Option<usize>,
    window: &mut Window,
) {
    let baseline = origin
        + point(
            px(0.),
            (height - line.ascent - line.descent) / 2. + line.ascent,
        );
    let mut remaining = limit.unwrap_or(usize::MAX);
    for run in &line.runs {
        for glyph in &run.glyphs {
            if remaining == 0 {
                return;
            }
            remaining -= 1;
            let glyph_origin = baseline + glyph.position;
            let result = if glyph.is_emoji {
                window.paint_emoji(glyph_origin, run.font_id, glyph.id, line.font_size)
            } else {
                window.paint_glyph(glyph_origin, run.font_id, glyph.id, line.font_size, color)
            };
            if let Err(error) = result {
                log::error!("painting track row text: {error:#}");
            }
        }
    }
}

fn reveal_line(cell: &TextCell, hitbox: Hitbox) -> impl IntoElement {
    let line = cell.line.clone();
    let color = cell.color;
    let height = cell.bounds.size.height;
    let solid_width = line.width + REVEAL_GAP;
    canvas(
        |_, _, _| {},
        move |bounds, (), window, cx| {
            if cx.has_active_drag() || window.last_input_was_touch() || !hitbox.is_hovered(window) {
                return;
            }
            let background = theme().track_bg_hover;
            let solid = Bounds::new(bounds.origin, size(solid_width, height));
            let fade = Bounds::new(point(solid.right(), solid.top()), size(REVEAL_FADE, height));
            window.paint_quad(fill(solid, background));
            window.paint_quad(fill(
                fade,
                linear_gradient(
                    90.,
                    linear_color_stop(background, 0.),
                    linear_color_stop(
                        Rgba {
                            a: 0.,
                            ..background
                        },
                        1.,
                    ),
                ),
            ));
            window.paint_layer(|window| {
                paint_line(&line, solid.origin, height, color, None, window);
            });
        },
    )
    .w(solid_width + REVEAL_FADE)
    .h(height)
}

fn centered_square(row: Bounds<Pixels>, x: Pixels, side: Pixels) -> Bounds<Pixels> {
    Bounds::new(point(x, row.center().y - side / 2.), size(side, side))
}

pub(crate) fn centered_icon(frame: Bounds<Pixels>, side: Pixels) -> Bounds<Pixels> {
    centered_square(frame, frame.center().x - side / 2., side)
}

pub(crate) fn prepaint_at(
    element: &mut AnyElement,
    bounds: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    element.prepaint_as_root(
        bounds.origin,
        bounds.size.map(AvailableSpace::Definite),
        window,
        cx,
    );
}

pub(crate) fn rounded_fill(
    bounds: Bounds<Pixels>,
    radius: Pixels,
    color: Rgba,
    window: &mut Window,
) {
    let mut quad = fill(bounds, color);
    quad.corner_radii = radius.into();
    window.paint_quad(quad);
}

pub(crate) fn paint_note_glyph(bounds: Bounds<Pixels>, note: &LineLayout, window: &mut Window) {
    let origin = point(bounds.center().x - note.width / 2., bounds.top());
    paint_line(
        note,
        origin,
        bounds.size.height,
        theme().artwork_fallback_text.into(),
        None,
        window,
    );
}
