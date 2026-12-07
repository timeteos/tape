//! Catalog rows share one column layout and route pointer input through the
//! visible list. Only artwork and icons need child elements.

use std::{
    borrow::Cow,
    cell::{Cell, OnceCell, RefCell},
    fmt::Arguments,
    io::{Cursor, Write},
    rc::Rc,
    sync::Arc,
};

use gpui::prelude::*;
use gpui::{
    AnyElement, App, AvailableSpace, Bounds, ContentMask, CursorStyle, Element, ElementId,
    EntityId, GlobalElementId, Hitbox, HitboxBehavior, Hsla, InspectorElementId, LayoutId,
    LineLayout, ObjectFit, Pixels, Point, Rgba, Style, TextRun, TextStyle, Window, canvas, fill,
    img, linear_color_stop, linear_gradient, point, px, relative, rems, size,
};
use smallvec::SmallVec;
use tape_app::{FileStatus as TrackFile, ListingWindow, TrackRowViewModel};

use super::{
    file_status::{FileStatus, file_status, scrub_indicator},
    now_playing::NowPlaying,
    sort_header::{ARTWORK_WIDTH, COLUMN_GAP, STATUS_WIDTH, TrackColumnLayout},
    ui::{artwork_file, icon},
};
use crate::{
    assets::MONO_FONT_FAMILY, helpers::duration_parts, icons::Icon, root::TapeRoot, theme::theme,
};

mod input;
pub(crate) use input::TrackListInput;
use input::{Hover, SubZone};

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

pub(crate) struct ScrubTrackRowElement {
    frame: Rc<TrackListFrame>,
    index: usize,
    columns: TrackColumnLayout,
    providing_devices: Rc<[String]>,
    playing: Option<NowPlaying>,
}

pub(crate) struct ScrubRowPaint {
    cells: [Option<TextCell>; 7],
    artwork_bounds: Bounds<Pixels>,
    artwork: Option<AnyElement>,
    indicator: AnyElement,
}

impl ScrubTrackRowElement {
    pub(crate) fn new(
        frame: Rc<TrackListFrame>,
        index: usize,
        columns: TrackColumnLayout,
        providing_devices: Rc<[String]>,
        playing: Option<NowPlaying>,
    ) -> Self {
        Self {
            frame,
            index,
            columns,
            providing_devices,
            playing,
        }
    }
}

impl IntoElement for ScrubTrackRowElement {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl Element for ScrubTrackRowElement {
    type RequestLayoutState = ();
    type PrepaintState = Option<ScrubRowPaint>;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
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
        style.size.height = self.frame.height.into();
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
    ) -> Option<ScrubRowPaint> {
        let visible = window.content_mask().bounds.intersect(&bounds);
        if visible.is_empty() {
            return None;
        }
        let track = self.frame.track(self.index)?;
        let text_style = self.frame.text.get_or_init(|| RowTextStyles::new(window));
        let layout = self.columns;
        let inner = Bounds::new(
            bounds.origin,
            size(bounds.size.width, bounds.size.height - px(1.)),
        );
        let status_bounds = centered_square(inner, bounds.left() + layout.leading.x, STATUS_WIDTH);
        let artwork_size = ARTWORK_WIDTH.min((bounds.size.height - px(8.)).max(px(0.)));
        let artwork_bounds = centered_square(
            inner,
            status_bounds.right() + COLUMN_GAP + (ARTWORK_WIDTH - artwork_size) / 2.,
            artwork_size,
        );
        let mut artwork = track_artwork_element(
            artwork_file(track.artwork.as_ref(), artwork_size.as_f32(), window),
            artwork_size,
            &text_style.note,
        );
        if let Some(artwork) = &mut artwork {
            prepaint_at(artwork, artwork_bounds, window, cx);
        }
        let (mut indicator, indicator_size) = match self.playing {
            Some(mark) => mark.indicator(),
            None => scrub_indicator(track, &self.providing_devices),
        };
        prepaint_at(
            &mut indicator,
            centered_icon(status_bounds, px(indicator_size)),
            window,
            cx,
        );
        let cells = shape_cells(track, layout, inner, text_style, window);
        Some(ScrubRowPaint {
            cells,
            artwork_bounds,
            artwork,
            indicator,
        })
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        state: &mut Option<ScrubRowPaint>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(row) = state else { return };
        let t = theme();
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            window.paint_layer(bounds, |window| {
                window.paint_quad(fill(
                    Bounds::new(
                        point(bounds.left(), bounds.bottom() - px(1.)),
                        size(bounds.size.width, px(1.)),
                    ),
                    t.border,
                ));
                if row.artwork.is_none() {
                    paint_note_bg(row.artwork_bounds, window);
                }
            });
            window.paint_layer(bounds, |window| {
                let text = self.frame.text.get().expect("prepaint set the text style");
                for (index, cell) in row.cells.iter().enumerate() {
                    if let Some(cell) = cell {
                        cell.paint(&text.ellipsis[usize::from(index >= 3)], window);
                    }
                }
                if let Some(artwork) = &mut row.artwork {
                    artwork.paint(window, cx);
                } else {
                    paint_note_glyph(row.artwork_bounds, &text.note, window);
                }
                row.indicator.paint(window, cx);
            });
        });
    }
}

fn track_artwork_element(
    path: Option<std::path::PathBuf>,
    artwork_size: Pixels,
    note: &Arc<LineLayout>,
) -> Option<AnyElement> {
    path.map(|path| {
        let note = note.clone();
        img(path)
            .size(artwork_size)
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
                .size(artwork_size)
                .into_any_element()
            })
            .into_any_element()
    })
}

pub(crate) struct TrackRowElement {
    frame: Rc<TrackListFrame>,
    index: usize,
    status: FileStatus,
    columns: TrackColumnLayout,
    selected: bool,
    picker_open: bool,
    playing: Option<NowPlaying>,
}

struct TextCell {
    bounds: Bounds<Pixels>,
    line: Arc<LineLayout>,
    color: Hsla,
}

pub(crate) struct RowPaint {
    hitbox: Hitbox,
    cells: [Option<TextCell>; 7],
    artwork_bounds: Bounds<Pixels>,
    artwork: Option<AnyElement>,
    status_bounds: Bounds<Pixels>,
    indicator: AnyElement,
    cancel: Option<AnyElement>,
    tag_bounds: Bounds<Pixels>,
    tag: AnyElement,
}

impl TrackRowElement {
    pub(crate) fn new(
        frame: Rc<TrackListFrame>,
        index: usize,
        columns: TrackColumnLayout,
        track: &TrackRowViewModel,
        root: &TapeRoot,
        playing: Option<NowPlaying>,
    ) -> Self {
        Self {
            frame,
            index,
            columns,
            status: file_status(
                track,
                &root.library_info_view.devices,
                &root.downloads_view.running,
            ),
            selected: root.selection.contains_track(&track.id, false),
            picker_open: root.tag_picker_on(&track.id),
            playing,
        }
    }

    /// A click on the file icon acts on the file, not on the track playing:
    /// its icon is the playing mark.
    fn file_acts(&self) -> bool {
        self.playing.is_none() && self.status.acts()
    }
}

impl IntoElement for TrackRowElement {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl Element for TrackRowElement {
    type RequestLayoutState = ();
    type PrepaintState = Option<RowPaint>;

    fn id(&self) -> Option<ElementId> {
        Some(("track-row", self.index).into())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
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
        style.size.height = self.frame.height.into();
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
    ) -> Option<RowPaint> {
        let visible = window.content_mask().bounds.intersect(&bounds);
        if visible.is_empty() {
            return None;
        }
        let track = self.frame.track(self.index).expect("row from this frame");
        let text_style = self.frame.text.get_or_init(|| RowTextStyles::new(window));
        let layout = self.columns;
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        let inner = Bounds::new(
            bounds.origin,
            size(bounds.size.width, bounds.size.height - px(1.)),
        );
        let row_x = bounds.left();
        let status_bounds = centered_square(inner, row_x + layout.leading.x, STATUS_WIDTH);
        let artwork_size = ARTWORK_WIDTH.min((bounds.size.height - px(8.)).max(px(0.)));
        let artwork_bounds = centered_square(
            inner,
            status_bounds.right() + COLUMN_GAP + (ARTWORK_WIDTH - artwork_size) / 2.,
            artwork_size,
        );
        let tag_size = layout
            .tags
            .width
            .min((inner.size.height - px(8.)).max(px(0.)));
        let tag_bounds = Bounds::new(
            point(row_x + layout.tags.x, inner.center().y - tag_size / 2.),
            size(layout.tags.width, tag_size),
        );
        let cells = shape_cells(track, layout, inner, text_style, window);
        let reveal = std::array::from_fn(|i| {
            cells[i]
                .as_ref()
                .filter(|cell| cell.line.width > cell.bounds.size.width)
                .map(|cell| cell.bounds)
        });

        let position = window.mouse_position();
        if visible.contains(&position) && !cx.has_active_drag() {
            if let Some(cell) = (0..3).find_map(|i| {
                reveal[i]
                    .filter(|bounds| bounds.contains(&position))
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
            if self.playing.is_none() {
                self.frame.input.prepaint_tooltip(
                    &track.id,
                    status_bounds.intersect(&visible),
                    hitbox.clone(),
                    &self.status,
                    window,
                    cx,
                );
            }
        }

        let mut artwork = track_artwork_element(
            artwork_file(track.artwork.as_ref(), artwork_size.as_f32(), window),
            artwork_size,
            &text_style.note,
        );
        if let Some(artwork) = &mut artwork {
            prepaint_at(artwork, artwork_bounds, window, cx);
        }
        let (mut indicator, indicator_size) = match self.playing {
            Some(mark) => mark.indicator(),
            None => self
                .status
                .indicator(("track-status", self.index).into(), false),
        };
        prepaint_at(
            &mut indicator,
            centered_icon(status_bounds, px(indicator_size)),
            window,
            cx,
        );
        let cancel =
            (self.status.is_transferring() && status_bounds.contains(&position)).then(|| {
                let (mut cancel, size) = self
                    .status
                    .indicator(("track-status", self.index).into(), true);
                prepaint_at(
                    &mut cancel,
                    centered_icon(status_bounds, px(size)),
                    window,
                    cx,
                );
                cancel
            });
        let mut tag = icon(Icon::Hash, 14., theme().text_primary);
        prepaint_at(&mut tag, centered_icon(tag_bounds, px(14.)), window, cx);

        self.frame.hits.borrow_mut().push(RowHit {
            index: self.index,
            hitbox: hitbox.clone(),
            status: status_bounds,
            tags: tag_bounds,
            reveal,
            file_acts: self.file_acts(),
        });
        Some(RowPaint {
            hitbox,
            cells,
            artwork_bounds,
            artwork,
            status_bounds,
            indicator,
            cancel,
            tag_bounds,
            tag,
        })
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        state: &mut Option<RowPaint>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(row) = state else { return };
        let t = theme();
        let hovered = !cx.has_active_drag()
            && !window.last_input_was_touch()
            && row.hitbox.is_hovered(window);
        let status_hovered = hovered && row.status_bounds.contains(&window.mouse_position());
        let tags_hovered = hovered && row.tag_bounds.contains(&window.mouse_position());
        if !cx.has_active_drag() {
            window.set_cursor_style(CursorStyle::PointingHand, &row.hitbox);
        }

        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            window.paint_layer(bounds, |window| {
                if self.selected || hovered {
                    window.paint_quad(fill(
                        bounds,
                        if self.selected {
                            t.ghost_selected
                        } else {
                            t.track_bg_hover
                        },
                    ));
                }
                let landing = self
                    .frame
                    .landing
                    .get()
                    .filter(|(index, _)| *index == self.index);
                let (y, height, color) = match landing {
                    Some((_, false)) => (bounds.top(), px(2.), t.accent),
                    Some((_, true)) => (bounds.bottom() - px(2.), px(2.), t.accent),
                    None => (bounds.bottom() - px(1.), px(1.), t.border),
                };
                window.paint_quad(fill(
                    Bounds::new(point(bounds.left(), y), size(bounds.size.width, height)),
                    color,
                ));
                if status_hovered && self.file_acts() {
                    rounded_fill(
                        row.status_bounds,
                        rems(0.125).to_pixels(window.rem_size()),
                        t.ghost_hover,
                        window,
                    );
                }
                let tag_color = if self.picker_open {
                    t.bg_active
                } else if tags_hovered {
                    t.bg_muted
                } else {
                    t.bg_base
                };
                rounded_fill(
                    row.tag_bounds,
                    rems(0.375).to_pixels(window.rem_size()),
                    tag_color,
                    window,
                );
                if row.artwork.is_none() {
                    paint_note_bg(row.artwork_bounds, window);
                }
            });
            window.paint_layer(bounds, |window| {
                let text = self.frame.text.get().expect("prepaint set the text style");
                for (index, cell) in row.cells.iter().enumerate() {
                    if let Some(cell) = cell {
                        cell.paint(&text.ellipsis[usize::from(index >= 3)], window);
                    }
                }
                if let Some(artwork) = &mut row.artwork {
                    artwork.paint(window, cx);
                } else {
                    paint_note_glyph(row.artwork_bounds, &text.note, window);
                }
                if let Some(cancel) = row.cancel.as_mut().filter(|_| status_hovered) {
                    cancel.paint(window, cx);
                } else {
                    row.indicator.paint(window, cx);
                }
                row.tag.paint(window, cx);
            });
        });
    }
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
        &text,
        style.font_size.to_pixels(window.rem_size()),
        &[run],
        None,
    )
}

fn shape_cells(
    track: &TrackRowViewModel,
    layout: TrackColumnLayout,
    row: Bounds<Pixels>,
    styles: &RowTextStyles,
    window: &Window,
) -> [Option<TextCell>; 7] {
    let t = theme();
    let main_color = if matches!(track.file, TrackFile::Local(_)) {
        styles.sans.color
    } else {
        t.text_muted.into()
    };
    std::array::from_fn(|index| {
        let col = layout.text[index]?;
        let mut buffer = [0; 32];
        let text = match index {
            0 => track.title.as_str(),
            1 => track.album.as_deref()?,
            2 => track.artist.as_str(),
            3 => format_number(&mut buffer, format_args!("{}", track.year?)),
            4 => format_number(&mut buffer, format_args!("{}", track.track_number?)),
            5 => format_number(&mut buffer, format_args!("{}", track.listen_count)),
            _ => match track.duration_ms {
                Some(duration) => {
                    let (minutes, seconds) = duration_parts(duration / 1_000);
                    format_number(&mut buffer, format_args!("{minutes:02}:{seconds:02}"))
                }
                None => "--:--",
            },
        };
        if text.is_empty() || col.width <= px(0.) {
            return None;
        }
        let style = if index < 3 {
            &styles.sans
        } else {
            &styles.mono
        };
        let color = if matches!(index, 3 | 4 | 5) {
            t.text_muted.into()
        } else {
            main_color
        };
        Some(TextCell {
            bounds: Bounds::new(
                point(row.left() + col.x, row.top()),
                size(col.width, row.size.height),
            ),
            line: shape(text, style, window),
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
            window.paint_layer(solid, |window| {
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

fn centered_icon(frame: Bounds<Pixels>, side: Pixels) -> Bounds<Pixels> {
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

pub(crate) fn paint_note_bg(bounds: Bounds<Pixels>, window: &mut Window) {
    rounded_fill(
        bounds,
        rems(0.25).to_pixels(window.rem_size()),
        theme().artwork_fallback_bg,
        window,
    );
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

pub(crate) fn paint_note(bounds: Bounds<Pixels>, note: &LineLayout, window: &mut Window) {
    paint_note_bg(bounds, window);
    window.paint_layer(bounds, |window| paint_note_glyph(bounds, note, window));
}
