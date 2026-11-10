//! What the search palette lists, as plain data: which rows, in which
//! order, and how the selection moves over them. No UI here.

/// The sections of the palette, in the order they are shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Section {
    Artists,
    Albums,
    Tracks,
}

impl Section {
    pub(crate) const ALL: [Section; 3] = [Section::Artists, Section::Albums, Section::Tracks];

    pub(crate) fn title(self) -> &'static str {
        match self {
            Section::Artists => "ARTISTS",
            Section::Albums => "ALBUMS",
            Section::Tracks => "TRACKS",
        }
    }

    pub(crate) fn slot(self) -> usize {
        match self {
            Section::Artists => 0,
            Section::Albums => 1,
            Section::Tracks => 2,
        }
    }
}

/// A section shows this many items until it is expanded.
pub(crate) const PREVIEW_ITEMS: usize = 5;

/// One row of the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Row {
    /// The title of a section; never selectable.
    Header(Section),
    /// The `index`th result of a section.
    Item { section: Section, index: usize },
    /// Expands the section; `hidden` items are not shown yet.
    ShowMore { section: Section, hidden: usize },
}

impl Row {
    pub(crate) fn is_selectable(&self) -> bool {
        !matches!(self, Row::Header(_))
    }
}

/// The rows for sections of these sizes (artists, albums, tracks): a header
/// per non-empty section, its first [`PREVIEW_ITEMS`] items (all of them
/// when `expanded`), and a "show more" row when items are left out.
pub(crate) fn display_rows(counts: [usize; 3], expanded: [bool; 3]) -> Vec<Row> {
    let mut rows = Vec::new();
    for section in Section::ALL {
        let count = counts[section.slot()];
        if count == 0 {
            continue;
        }
        rows.push(Row::Header(section));
        let shown = if expanded[section.slot()] {
            count
        } else {
            count.min(PREVIEW_ITEMS)
        };
        rows.extend((0..shown).map(|index| Row::Item { section, index }));
        if shown < count {
            rows.push(Row::ShowMore {
                section,
                hidden: count - shown,
            });
        }
    }
    rows
}

/// The first row a selection can rest on.
pub(crate) fn first_selectable(rows: &[Row]) -> Option<usize> {
    rows.iter().position(Row::is_selectable)
}

/// The selection moved by one selectable row (`forward`: down), wrapping
/// around at the ends and skipping headers. With no selection, down picks
/// the first row and up the last. `None` when no row can be selected.
pub(crate) fn move_selection(
    rows: &[Row],
    selected: Option<usize>,
    forward: bool,
) -> Option<usize> {
    let selectable: Vec<usize> = (0..rows.len())
        .filter(|&i| rows[i].is_selectable())
        .collect();
    if selectable.is_empty() {
        return None;
    }
    let position = selected.and_then(|row| selectable.iter().position(|&i| i == row));
    let next = match (position, forward) {
        (None, true) => 0,
        (None, false) => selectable.len() - 1,
        (Some(p), true) => (p + 1) % selectable.len(),
        (Some(p), false) => (p + selectable.len() - 1) % selectable.len(),
    };
    Some(selectable[next])
}

#[cfg(test)]
mod tests {
    use super::*;

    const FOLDED: [bool; 3] = [false; 3];

    fn item(section: Section, index: usize) -> Row {
        Row::Item { section, index }
    }

    #[test]
    fn no_result_has_no_row() {
        assert!(display_rows([0, 0, 0], FOLDED).is_empty());
    }

    #[test]
    fn empty_sections_have_no_header() {
        let rows = display_rows([0, 1, 0], FOLDED);
        assert_eq!(
            rows,
            [Row::Header(Section::Albums), item(Section::Albums, 0)]
        );
    }

    #[test]
    fn a_section_of_five_has_no_show_more_row() {
        let rows = display_rows([5, 0, 0], FOLDED);
        assert_eq!(rows.len(), 6);
        assert!(!rows.iter().any(|r| matches!(r, Row::ShowMore { .. })));
    }

    #[test]
    fn a_longer_section_shows_five_and_how_many_are_left() {
        let rows = display_rows([0, 0, 8], FOLDED);
        assert_eq!(rows.len(), 1 + 5 + 1);
        assert_eq!(rows[0], Row::Header(Section::Tracks));
        assert_eq!(rows[5], item(Section::Tracks, 4));
        assert_eq!(
            rows[6],
            Row::ShowMore {
                section: Section::Tracks,
                hidden: 3
            }
        );
    }

    #[test]
    fn an_expanded_section_shows_everything_and_the_others_stay_folded() {
        let rows = display_rows([7, 0, 7], [false, false, true]);
        let artists = rows
            .iter()
            .filter(|r| {
                matches!(
                    r,
                    Row::Item {
                        section: Section::Artists,
                        ..
                    }
                )
            })
            .count();
        let tracks = rows
            .iter()
            .filter(|r| {
                matches!(
                    r,
                    Row::Item {
                        section: Section::Tracks,
                        ..
                    }
                )
            })
            .count();
        assert_eq!((artists, tracks), (5, 7));
        let more: Vec<_> = rows
            .iter()
            .filter(|r| matches!(r, Row::ShowMore { .. }))
            .collect();
        assert_eq!(
            more,
            [&Row::ShowMore {
                section: Section::Artists,
                hidden: 2
            }]
        );
    }

    #[test]
    fn sections_come_in_order() {
        let rows = display_rows([1, 1, 1], FOLDED);
        let headers: Vec<_> = rows
            .iter()
            .filter_map(|r| match r {
                Row::Header(s) => Some(*s),
                _ => None,
            })
            .collect();
        assert_eq!(headers, Section::ALL);
    }

    #[test]
    fn the_selection_skips_headers_and_wraps() {
        let rows = display_rows([1, 1, 0], FOLDED); // H, a, H, b
        assert_eq!(first_selectable(&rows), Some(1));
        assert_eq!(move_selection(&rows, Some(1), true), Some(3));
        assert_eq!(move_selection(&rows, Some(3), true), Some(1));
        assert_eq!(move_selection(&rows, Some(3), false), Some(1));
        assert_eq!(move_selection(&rows, Some(1), false), Some(3));
    }

    #[test]
    fn the_selection_starts_at_an_end_and_steps_on_show_more_rows() {
        let rows = display_rows([0, 0, 6], FOLDED); // H, 5 items, more
        assert_eq!(move_selection(&rows, None, true), Some(1));
        assert_eq!(move_selection(&rows, None, false), Some(6));
        assert_eq!(move_selection(&rows, Some(5), true), Some(6));
        assert_eq!(move_selection(&[], None, true), None);
        assert_eq!(first_selectable(&[]), None);
    }
}
