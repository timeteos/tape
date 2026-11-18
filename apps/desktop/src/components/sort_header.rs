//! The header cell of a sortable column, shared by the track list and the
//! album grid, and the column widths the track header and its rows share.

use gpui::prelude::*;
use gpui::{App, ClickEvent, Div, ElementId, FontWeight, Stateful, Styled, Window, div, relative};
use tape_app::TrackColumns;
use tape_core::{SortOrder, TrackSort};

use crate::components::ui::h_flex;
use crate::theme::theme;

/// The row's status icon (20), its gap (8) and the artwork (28).
pub(crate) const LEADING_WIDTH: f32 = 20. + 8. + 28.;
pub(crate) const YEAR_WIDTH: f32 = 56.;
pub(crate) const NUMBER_WIDTH: f32 = 44.;
/// The row's tag button, which the header leaves empty.
pub(crate) const TAG_BUTTON_WIDTH: f32 = 28.;
pub(crate) const TITLE_BASIS: f32 = 0.38;
pub(crate) const ALBUM_BASIS: f32 = 0.28;
pub(crate) const ARTIST_BASIS: f32 = 0.24;

/// Settings affect metadata columns. The title and tag order stay eligible.
pub(crate) fn track_column_visible(columns: TrackColumns, key: TrackSort) -> bool {
    match key {
        TrackSort::TagOrder | TrackSort::Title => true,
        TrackSort::Album => columns.album,
        TrackSort::Artist => columns.artist,
        TrackSort::Year => columns.year,
        TrackSort::TrackNumber => columns.number,
        TrackSort::Duration => columns.duration,
    }
}

/// A column that shares the row's free width, in proportion to `basis`.
pub(crate) fn growing<E: Styled>(cell: E, basis: f32) -> E {
    cell.flex_grow(1.)
        .flex_basis(relative(basis))
        .min_w_0()
        .truncate()
        .text_left()
}

/// A column of a fixed width.
pub(crate) fn fixed<E: Styled>(cell: E, width: gpui::Pixels) -> E {
    cell.w(width).flex_none().truncate().text_left()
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
/// The first key is bold and in the primary colour; the caller sets the
/// colour of the others.
pub(crate) fn sort_header_cell(
    id: impl Into<ElementId>,
    label: &'static str,
    mark: Option<SortMark>,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let first = mark.is_some_and(|mark| mark.rank == 1);
    h_flex()
        .id(id)
        .gap_1()
        .cursor_pointer()
        .when(first, |cell| {
            cell.font_weight(FontWeight::SEMIBOLD)
                .text_color(theme().text_primary)
        })
        .child(label)
        .children(mark.map(|mark| {
            let arrow = match mark.ascending {
                Some(true) => "↑",
                Some(false) => "↓",
                None => "",
            };
            div().text_xs().child(format!("{arrow}{}", mark.rank))
        }))
        .on_click(on_click)
}

#[cfg(test)]
mod tests;
