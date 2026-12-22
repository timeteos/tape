//! The header cell of a sortable column, shared by the track list and the
//! album grid, and the column widths the track header and its rows share.

use std::{cell::Cell, rc::Rc};

use gpui::prelude::*;
use gpui::{
    AnyElement, App, AvailableSpace, Bounds, ClickEvent, Div, ElementId, FontWeight, Pixels,
    Stateful, Styled, Window, canvas, div, fill, point, px, rems, size,
};
use tape_app::TrackColumns;
use tape_core::SortOrder;

use crate::components::ui::{h_flex, mono};
use crate::theme::theme;

pub(crate) const STATUS_WIDTH: Pixels = px(20.);
pub(crate) const ARTWORK_WIDTH: Pixels = px(28.);
pub(crate) const COLUMN_GAP: Pixels = px(8.);
pub(crate) const ROW_PADDING: Pixels = px(12.);
const LEADING_WIDTH: Pixels = px(20. + 8. + 28.);
const YEAR_WIDTH: Pixels = px(96.);
const NUMBER_WIDTH: Pixels = px(44.);
const LISTENS_WIDTH: Pixels = px(80.);
const ELO_WIDTH: Pixels = px(56.);
const SIZE_WIDTH: Pixels = px(80.);
pub(crate) const TAG_BUTTON_WIDTH: Pixels = px(28.);
const BASES: [f32; 3] = [0.38, 0.28, 0.24];
/// The columns of text, from the title to the duration.
pub(crate) const TEXT_COLUMNS: usize = 9;
const HEADER_HEIGHT: Pixels = px(28.);

#[derive(Clone, Copy)]
pub(crate) struct TrackColumn {
    pub x: Pixels,
    pub width: Pixels,
}

#[derive(Clone, Copy)]
pub(crate) struct TrackColumnLayout {
    pub leading: TrackColumn,
    pub text: [Option<TrackColumn>; TEXT_COLUMNS],
    pub tags: TrackColumn,
}

impl TrackColumnLayout {
    pub(crate) fn compute(row_width: Pixels, columns: TrackColumns, duration: Pixels) -> Self {
        let inner = (row_width - ROW_PADDING * 2.).max(px(0.));
        let widths = [
            Some(inner * BASES[0]),
            columns.album.then_some(inner * BASES[1]),
            columns.artist.then_some(inner * BASES[2]),
            columns.year.then_some(YEAR_WIDTH),
            columns.number.then_some(NUMBER_WIDTH),
            columns.listens.then_some(LISTENS_WIDTH),
            columns.elo.then_some(ELO_WIDTH),
            columns.size.then_some(SIZE_WIDTH),
            columns.duration.then_some(duration),
        ];
        let gaps = widths.iter().flatten().count() + 1;
        let reserved = LEADING_WIDTH + TAG_BUTTON_WIDTH + COLUMN_GAP * gaps as f32;
        let fixed: Pixels = widths[3..].iter().flatten().copied().sum();
        let flex_space = (inner - reserved - fixed).max(px(0.));
        let basis: Pixels = widths[..3].iter().flatten().copied().sum();
        let flex_count = widths[..3].iter().flatten().count() as f32;
        let mut x = ROW_PADDING;
        let mut place = |width| {
            let column = TrackColumn { x, width };
            x += width + COLUMN_GAP;
            column
        };
        let leading = place(LEADING_WIDTH);
        let mut text = [None; TEXT_COLUMNS];
        // The tag button is between the size and the duration, the last.
        let last = TEXT_COLUMNS - 1;
        for i in 0..last {
            text[i] = widths[i].map(|width| {
                // The old flex items have equal grow factors and shrink in
                // proportion to their bases. Fixed items never shrink.
                let width = if i >= 3 {
                    width
                } else if flex_space >= basis {
                    width + (flex_space - basis) / flex_count
                } else {
                    flex_space * (width / basis)
                };
                place(width)
            });
        }
        let tags = place(TAG_BUTTON_WIDTH);
        text[last] = widths[last].map(place);
        Self {
            leading,
            text,
            tags,
        }
    }
}

/// The header and rows have the same inset and share the geometry computed
/// at the first prepaint after a width change.
pub(crate) struct TrackColumnsForFrame {
    columns: TrackColumns,
    duration: Pixels,
    layout: Cell<Option<(Pixels, TrackColumnLayout)>>,
}

impl TrackColumnsForFrame {
    pub(crate) fn new(columns: TrackColumns, duration: Pixels) -> Self {
        Self {
            columns,
            duration,
            layout: Cell::new(None),
        }
    }

    pub(crate) fn at_width(&self, width: Pixels) -> TrackColumnLayout {
        if let Some((cached_width, layout)) = self.layout.get()
            && cached_width == width
        {
            return layout;
        }
        let layout = TrackColumnLayout::compute(width, self.columns, self.duration);
        self.layout.set(Some((width, layout)));
        layout
    }
}

pub(crate) fn track_sort_header(
    columns: Rc<TrackColumnsForFrame>,
    inset: Pixels,
    mut leading: Option<AnyElement>,
    mut text: [Option<AnyElement>; TEXT_COLUMNS],
) -> impl IntoElement {
    canvas(
        move |bounds, window, cx| {
            let row_width = (bounds.size.width - inset * 2.).max(px(0.));
            let layout = columns.at_width(row_width);
            for (column, cell) in std::iter::once((Some(layout.leading), &mut leading))
                .chain(layout.text.into_iter().zip(&mut text))
            {
                if let (Some(column), Some(cell)) = (column, cell.as_mut()) {
                    let available = size(
                        AvailableSpace::Definite(column.width),
                        AvailableSpace::Definite(HEADER_HEIGHT),
                    );
                    let cell_size = cell.layout_as_root(available, window, cx);
                    let origin = bounds.origin
                        + point(
                            inset + column.x,
                            (HEADER_HEIGHT - px(1.) - cell_size.height) / 2.,
                        );
                    cell.prepaint_at(origin, window, cx);
                }
            }
            (leading, text)
        },
        move |bounds, (mut leading, mut text), window, cx| {
            window.paint_quad(fill(
                Bounds::new(
                    point(bounds.left() + inset, bounds.bottom() - px(1.)),
                    size((bounds.size.width - inset * 2.).max(px(0.)), px(1.)),
                ),
                theme().border,
            ));
            for cell in leading.iter_mut().chain(text.iter_mut().flatten()) {
                cell.paint(window, cx);
            }
        },
    )
    .w_full()
    .h(HEADER_HEIGHT)
    .flex_none()
}
/// The row of sort cells under the content header, inside the catalog
/// gutters: the tracks' column header and the albums' sort keys are at the
/// same place.
pub(crate) fn sort_row() -> Div {
    h_flex()
        .w_full()
        .h(HEADER_HEIGHT)
        .px(ROW_PADDING)
        .gap(COLUMN_GAP)
        .border_b_1()
        .border_color(theme().border)
}

/// A column's place in the sort: 1 for the first key. `sort_mark` always
/// gives its direction; the tag-order column clears it, as a tag's own order
/// has no direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SortMark {
    pub rank: usize,
    pub ascending: Option<bool>,
}

/// Where `key` is in `sort`, if it is.
pub(crate) fn sort_mark<K: Copy + PartialEq>(sort: &[SortOrder<K>], key: K) -> Option<SortMark> {
    let index = sort.iter().position(|by| by.sort == key)?;
    Some(SortMark {
        rank: index + 1,
        ascending: Some(sort[index].ascending),
    })
}

/// A header cell: the label, then its arrow and rank when it is in the sort.
/// In 11px mono, the label in lower case. The first key is bold and in the
/// primary colour, the others faint.
pub(crate) fn sort_header_cell(
    id: impl Into<ElementId>,
    label: &'static str,
    mark: Option<SortMark>,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let first = mark.is_some_and(|mark| mark.rank == 1);
    mono(h_flex())
        .id(id)
        .gap_1()
        .cursor_pointer()
        .text_size(rems(11. / 16.))
        .text_color(theme().text_faint)
        .when(first, |cell| {
            cell.font_weight(FontWeight::SEMIBOLD)
                .text_color(theme().text_primary)
        })
        .child(label.to_lowercase())
        .children(mark.map(|mark| {
            let arrow = match mark.ascending {
                Some(true) => "↑",
                Some(false) => "↓",
                None => "",
            };
            div().child(format!("{arrow}{}", mark.rank))
        }))
        .on_click(on_click)
}

#[cfg(test)]
mod tests;
