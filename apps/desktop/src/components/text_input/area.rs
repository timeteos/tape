//! A text area: a [`TextInput`] of several rows ([`TextInput::multiline`]).
//! Its text keeps its line breaks and wraps at the field's width; the field
//! scrolls up and down to keep the cursor in view, and with the wheel.
//!
//! [`AreaLayout`] maps byte offsets to positions and back, for painting, the
//! mouse, up and down, and the platform input handler.

use gpui::prelude::*;
use gpui::{
    App, Bounds, ContentMask, ElementId, ElementInputHandler, Entity, GlobalElementId, LayoutId,
    PaintQuad, Pixels, Point, SharedString, Style, Window, WrappedLine, fill, point, px, relative,
    size,
};

use super::TextInput;
use super::element::display_runs;
use crate::theme::theme;

/// The lines of a text area as last painted.
pub(super) struct AreaLayout {
    /// The content they were shaped from: empty while the placeholder shows.
    pub(super) text: SharedString,
    pub(super) line_height: Pixels,
    lines: Vec<AreaLine>,
}

/// One line of the text (up to a line break), in one or more rows.
struct AreaLine {
    /// Its first byte in the text.
    start: usize,
    /// The top of its first row, from the top of the text.
    top: Pixels,
    wrapped: WrappedLine,
}

impl AreaLayout {
    pub(super) fn height(&self) -> Pixels {
        self.lines.last().map_or(px(0.), |line| {
            line.top + line.wrapped.size(self.line_height).height
        })
    }

    /// The top left of the character at `index`, from the top left of the
    /// text. At a wrap, the start of the row after, where
    /// [`Self::index_for_position`] puts that offset too.
    pub(super) fn position_for_index(&self, index: usize) -> Point<Pixels> {
        let Some(line) = self.lines.iter().rev().find(|line| line.start <= index) else {
            return Point::default();
        };
        let index = index - line.start;
        // GPUI puts an offset at a wrap at the end of the row before.
        let runs = line.wrapped.runs();
        let wrap_row = line
            .wrapped
            .wrap_boundaries()
            .iter()
            .position(|wrap| runs[wrap.run_ix].glyphs[wrap.glyph_ix].index == index);
        if let Some(row) = wrap_row {
            return point(px(0.), line.top + self.line_height * (row + 1) as f32);
        }
        let position = line
            .wrapped
            .position_for_index(index, self.line_height)
            .unwrap_or_default();
        point(position.x, line.top + position.y)
    }

    /// The offset closest to `position`, from the top left of the text.
    pub(super) fn index_for_position(&self, position: Point<Pixels>) -> usize {
        let Some(line) = self
            .lines
            .iter()
            .rev()
            .find(|line| line.top <= position.y)
            .or(self.lines.first())
        else {
            return 0;
        };
        // Inside the line's rows: above the first is the first, below the
        // last is the last.
        let height = line.wrapped.size(self.line_height).height;
        let y = (position.y - line.top).max(px(0.)).min(height - px(1.));
        let index = line
            .wrapped
            .closest_index_for_position(point(position.x.max(px(0.)), y), self.line_height)
            .unwrap_or_else(|index| index);
        line.start + index
    }

    /// The rectangles that show `range` selected, from the top left of the
    /// text, out to `width` where a row's selection goes on to the next.
    fn selection_rects(
        &self,
        range: &std::ops::Range<usize>,
        width: Pixels,
    ) -> Vec<Bounds<Pixels>> {
        // A selected line break shows as a narrow box past the line's end.
        let line_break = px(6.);
        let mut rects = Vec::new();
        for line in &self.lines {
            let end = line.start + line.wrapped.len();
            let start = range.start.max(line.start);
            let stop = range.end.min(end);
            let selects_break = range.start <= end && range.end > end;
            if start > stop || (start == stop && !selects_break) {
                continue;
            }
            let first = self.position_for_index(start);
            let last = self.position_for_index(stop);
            let rows = ((last.y - first.y) / self.line_height).round() as usize;
            for row in 0..=rows {
                let top = first.y + self.line_height * row as f32;
                let left = if row == 0 { first.x } else { px(0.) };
                let right = if row == rows {
                    last.x + if selects_break { line_break } else { px(0.) }
                } else {
                    width
                };
                rects.push(Bounds::from_corners(
                    point(left, top),
                    point(right, top + self.line_height),
                ));
            }
        }
        rects
    }
}

pub(super) struct TextAreaElement {
    pub(super) input: Entity<TextInput>,
}

pub(super) struct PrepaintState {
    layout: Option<AreaLayout>,
    scroll_y: Pixels,
    cursor: Option<PaintQuad>,
    selection: Vec<PaintQuad>,
}

impl IntoElement for TextAreaElement {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for TextAreaElement {
    type RequestLayoutState = ();
    type PrepaintState = PrepaintState;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let rows = self.input.read(cx).rows.unwrap_or(1);
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = (window.line_height() * rows as f32).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let t = theme();
        let input = self.input.read(cx);
        let style = window.text_style();
        let line_height = window.line_height();
        let (display_text, runs) = display_runs(input, &style);
        let font_size = style.font_size.to_pixels(window.rem_size());
        // Room for the cursor after the longest row.
        let wrap_width = (bounds.size.width - px(2.)).max(px(1.));
        let wrapped = window
            .text_system()
            .shape_text(display_text, font_size, &runs, Some(wrap_width), None)
            .unwrap_or_default();

        let mut lines = Vec::with_capacity(wrapped.len());
        let (mut start, mut top) = (0, px(0.));
        for wrapped in wrapped {
            let (len, height) = (wrapped.len(), wrapped.size(line_height).height);
            lines.push(AreaLine {
                start,
                top,
                wrapped,
            });
            start += len + 1;
            top += height;
        }
        let layout = AreaLayout {
            text: input.content.clone(),
            line_height,
            lines,
        };

        // Scroll just enough for the cursor to show, when it moved or the
        // text changed; the wheel scrolls freely.
        let cursor = layout.position_for_index(input.cursor_offset());
        let height = bounds.size.height;
        let mut scroll_y = input.scroll_y;
        if input.revealed != (input.cursor_offset(), input.content.len()) {
            if cursor.y + line_height > scroll_y + height {
                scroll_y = cursor.y + line_height - height;
            }
            if cursor.y < scroll_y {
                scroll_y = cursor.y;
            }
        }
        scroll_y = scroll_y
            .min((layout.height() - height).max(px(0.)))
            .max(px(0.));

        let origin = point(bounds.left(), bounds.top() - scroll_y);
        let (cursor, selection) = if input.selected_range.is_empty() {
            let quad = fill(
                Bounds::new(origin + cursor, size(px(1.5), line_height)),
                t.text_primary,
            );
            (Some(quad), Vec::new())
        } else {
            let rects = layout.selection_rects(&input.selected_range, bounds.size.width);
            let quads = rects
                .into_iter()
                .map(|rect| fill(rect + origin, t.selection))
                .collect();
            (None, quads)
        };
        PrepaintState {
            layout: Some(layout),
            scroll_y,
            cursor,
            selection,
        }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus_handle = self.input.read(cx).focus_handle.clone();
        window.handle_input(
            &focus_handle,
            ElementInputHandler::new(bounds, self.input.clone()),
            cx,
        );
        let scroll_y = prepaint.scroll_y;
        let layout = prepaint.layout.take().expect("prepaint lays the lines out");
        let focused = focus_handle.is_focused(window);
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            if focused {
                for quad in prepaint.selection.drain(..) {
                    window.paint_quad(quad);
                }
            }
            for line in &layout.lines {
                let top = bounds.top() - scroll_y + line.top;
                let height = line.wrapped.size(layout.line_height).height;
                if top + height < bounds.top() || top > bounds.bottom() {
                    continue;
                }
                let _ = line.wrapped.paint(
                    point(bounds.left(), top),
                    layout.line_height,
                    gpui::TextAlign::Left,
                    None,
                    window,
                    cx,
                );
            }
            if focused && let Some(cursor) = prepaint.cursor.take() {
                window.paint_quad(cursor);
            }
        });

        self.input.update(cx, |input, _cx| {
            input.revealed = (input.cursor_offset(), input.content.len());
            input.last_area = Some(layout);
            input.last_bounds = Some(bounds);
            input.scroll_y = scroll_y;
        });
    }
}
