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
mod tests;
