//! The selection: rows of one kind, on one surface. Track rows of the
//! listing or of the detail side panel, album cards of the grid, artist rows
//! of the list. The home page mixes kinds and has none.

use std::collections::BTreeMap;

use gpui::{Context, Modifiers};
use tape_app::{
    AppCommand, CatalogViewModel, DownloadScope, Page, PlaybackCommand, QueueSource, TagCommand,
};
use tape_core::{AlbumId, ArtistId, TagId, TrackId};

use super::TapeRoot;

/// Rows selected by their place in a listing (Ctrl/Cmd- or Shift-click).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RowSelection<Id> {
    /// By row: in the listing's order, rows no longer loaded included. It is
    /// the order a drag adds them to a tag in.
    rows: BTreeMap<usize, Id>,
    /// The row a Shift-click extends the selection from.
    anchor: Option<usize>,
}

impl<Id> Default for RowSelection<Id> {
    fn default() -> Self {
        Self {
            rows: BTreeMap::new(),
            anchor: None,
        }
    }
}

impl<Id: Clone + PartialEq> RowSelection<Id> {
    fn contains(&self, id: &Id) -> bool {
        self.rows.values().any(|selected| selected == id)
    }

    /// The ids, in the listing's order.
    fn ids(&self) -> Vec<Id> {
        self.rows.values().cloned().collect()
    }

    /// Whether the rows selected among those loaded (`rows`, from row
    /// `first`) still hold the ids selected there.
    fn holds(&self, rows: &[Id], first: usize) -> bool {
        self.rows
            .range(first..first + rows.len())
            .all(|(&index, id)| rows[index - first] == *id)
    }

    /// A Ctrl/Cmd-click on row `index` toggles it and anchors there; a
    /// Shift-click (`extend`) selects the rows from the anchor to it. `rows`
    /// are the ids of those loaded, from row `first` of the listing: a range
    /// covering rows that are not loaded selects only the loaded ones, and a
    /// click on a row not loaded does nothing.
    fn click(&mut self, rows: &[Id], first: usize, index: usize, extend: bool) {
        let Some(row) = index.checked_sub(first).and_then(|at| rows.get(at)) else {
            return;
        };
        match self.anchor.filter(|_| extend) {
            Some(anchor) => {
                let from = anchor.min(index).max(first);
                let to = (anchor.max(index) + 1).min(first + rows.len());
                self.rows = (from..to)
                    .map(|index| (index, rows[index - first].clone()))
                    .collect();
            }
            None => {
                // By id: rows that moved since must not hold it twice.
                match self.rows.iter().find(|(_, id)| *id == row) {
                    Some((&at, _)) => {
                        self.rows.remove(&at);
                    }
                    None => {
                        self.rows.insert(index, row.clone());
                    }
                }
                self.anchor = Some(index);
            }
        }
    }
}

/// What is selected. Its kind is the surface's: a click on another kind or
/// another surface starts a new selection.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) enum Selection {
    #[default]
    None,
    /// Track rows of the listing or, `in_panel`, of the side panel.
    Tracks {
        in_panel: bool,
        rows: RowSelection<TrackId>,
    },
    Albums(RowSelection<AlbumId>),
    Artists(RowSelection<ArtistId>),
}

impl Selection {
    pub(crate) fn is_in_panel(&self) -> bool {
        matches!(self, Self::Tracks { in_panel: true, .. })
    }

    pub(crate) fn is_empty(&self) -> bool {
        match self {
            Self::None => true,
            Self::Tracks { rows, .. } => rows.rows.is_empty(),
            Self::Albums(rows) => rows.rows.is_empty(),
            Self::Artists(rows) => rows.rows.is_empty(),
        }
    }

    /// How many items are selected.
    pub(crate) fn len(&self) -> usize {
        match self {
            Self::None => 0,
            Self::Tracks { rows, .. } => rows.rows.len(),
            Self::Albums(rows) => rows.rows.len(),
            Self::Artists(rows) => rows.rows.len(),
        }
    }

    pub(crate) fn contains_track(&self, track: &TrackId, in_panel: bool) -> bool {
        matches!(self, Self::Tracks { in_panel: here, rows } if *here == in_panel && rows.contains(track))
    }

    /// Whether the album or artist of `page` is selected.
    pub(crate) fn contains(&self, page: &Page) -> bool {
        match (self, page) {
            (Self::Albums(rows), Page::Album(id)) => rows.contains(id),
            (Self::Artists(rows), Page::Artist(id)) => rows.contains(id),
            _ => false,
        }
    }

    /// The tracks selected, in the listing's order; none if what is
    /// selected is not tracks.
    pub(crate) fn tracks(&self) -> Vec<TrackId> {
        match self {
            Self::Tracks { rows, .. } => rows.ids(),
            _ => Vec::new(),
        }
    }

    /// The albums or artists selected, in the listing's order.
    pub(crate) fn collections(&self) -> Option<Collections> {
        match self {
            Self::Albums(rows) if !rows.rows.is_empty() => Some(Collections::Albums(rows.ids())),
            Self::Artists(rows) if !rows.rows.is_empty() => Some(Collections::Artists(rows.ids())),
            _ => None,
        }
    }

    /// Whether the listing's selection still holds the rows `view` shows
    /// where it was made. Rows that moved (a sync, an edit, a deletion)
    /// would make an index name another item. The panel's selection is
    /// the panel's to check.
    pub(crate) fn holds(&self, view: &CatalogViewModel) -> bool {
        fn ids<Row, Id: Clone>(rows: &[Row], id: impl Fn(&Row) -> &Id) -> Vec<Id> {
            rows.iter().map(|row| id(row).clone()).collect()
        }
        match (self, view) {
            (Self::None | Self::Tracks { in_panel: true, .. }, _) => true,
            (Self::Tracks { rows, .. }, view) => {
                let (first, shown) = shown_tracks(view);
                rows.holds(&shown, first)
            }
            (Self::Albums(rows), CatalogViewModel::Albums(data)) => rows.holds(
                &ids(&data.window.rows, |row| &row.id),
                data.window.metadata.visible_range.start,
            ),
            (Self::Artists(rows), CatalogViewModel::Artists(data)) => rows.holds(
                &ids(&data.window.rows, |row| &row.id),
                data.window.metadata.visible_range.start,
            ),
            _ => false,
        }
    }

    /// What an action on the album or artist of `page` acts on: the
    /// selection if it is part of it, else it alone.
    pub(crate) fn collections_with(&self, page: &Page) -> Collections {
        match self.contains(page).then(|| self.collections()).flatten() {
            Some(collections) => collections,
            None => Collections::of(page),
        }
    }
}

/// Albums or artists that an action takes together, in the listing's order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Collections {
    Albums(Vec<AlbumId>),
    Artists(Vec<ArtistId>),
}

impl Collections {
    pub(crate) fn of(page: &Page) -> Self {
        match page {
            Page::Album(id) => Self::Albums(vec![id.clone()]),
            Page::Artist(id) => Self::Artists(vec![id.clone()]),
        }
    }

    pub(crate) fn len(&self) -> usize {
        match self {
            Self::Albums(ids) => ids.len(),
            Self::Artists(ids) => ids.len(),
        }
    }

    /// `1 album`, `3 artists`.
    pub(crate) fn count_text(&self) -> String {
        let page = match self {
            Self::Albums(ids) => ids.first().cloned().map(Page::Album),
            Self::Artists(ids) => ids.first().cloned().map(Page::Artist),
        };
        match page {
            Some(page) => count_text(&page, self.len()),
            None => String::new(),
        }
    }

    pub(crate) fn pages(&self) -> Vec<Page> {
        match self {
            Self::Albums(ids) => ids.iter().cloned().map(Page::Album).collect(),
            Self::Artists(ids) => ids.iter().cloned().map(Page::Artist).collect(),
        }
    }

    pub(crate) fn scope(&self) -> DownloadScope {
        match self {
            Self::Albums(ids) => DownloadScope::Albums(ids.clone()),
            Self::Artists(ids) => DownloadScope::Artists(ids.clone()),
        }
    }

    pub(crate) fn queue_source(&self) -> QueueSource {
        match self {
            Self::Albums(ids) => QueueSource::Albums(ids.clone()),
            Self::Artists(ids) => QueueSource::Artists(ids.clone()),
        }
    }

    pub(crate) fn add_to_tag(&self, tag_id: TagId) -> TagCommand {
        match self {
            Self::Albums(ids) => TagCommand::AddAlbumsToTag {
                tag_id,
                album_ids: ids.clone(),
            },
            Self::Artists(ids) => TagCommand::AddArtistsToTag {
                tag_id,
                artist_ids: ids.clone(),
            },
        }
    }
}

/// `count` albums or artists, as `page` is one: `1 album`, `3 artists`.
pub(crate) fn count_text(page: &Page, count: usize) -> String {
    let (one, many) = match page {
        Page::Album(_) => ("album", "albums"),
        Page::Artist(_) => ("artist", "artists"),
    };
    match count {
        1 => format!("1 {one}"),
        count => format!("{count} {many}"),
    }
}

/// The ids of the track rows a view shows, and the place in the listing of
/// the first one (`first`: a listing loads a window of its rows). A page's
/// rows are numbered through its albums, discs and all.
fn shown_tracks(view: &CatalogViewModel) -> (usize, Vec<TrackId>) {
    match view {
        CatalogViewModel::Tracks(data) => (
            data.window.metadata.visible_range.start,
            data.window.rows.iter().map(|row| row.id.clone()).collect(),
        ),
        CatalogViewModel::Album { album, .. } => {
            (0, album.tracks.iter().map(|t| t.id.clone()).collect())
        }
        CatalogViewModel::Artist { artist, .. } => (
            0,
            artist
                .albums
                .iter()
                .flat_map(|album| &album.tracks)
                .map(|track| track.id.clone())
                .collect(),
        ),
        CatalogViewModel::Home(_) | CatalogViewModel::Albums(_) | CatalogViewModel::Artists(_) => {
            (0, Vec::new())
        }
    }
}

impl TapeRoot {
    pub(crate) fn clear_selection(&mut self) {
        self.selection = Selection::default();
    }

    /// Clears the selection if it belongs to the surface being left or
    /// updated: the side panel (`in_panel`) or the listing.
    pub(crate) fn leave_selection_surface(&mut self, in_panel: bool) -> bool {
        if self.selection.is_in_panel() != in_panel {
            return false;
        }
        let had_selection = !self.selection.is_empty();
        self.clear_selection();
        had_selection
    }

    /// A click on the track row `index` of the rows shown: Ctrl/Cmd toggles
    /// it, Shift extends the selection from the anchor; a plain click clears
    /// the selection and plays the track, if its file is here.
    pub(crate) fn track_clicked(
        &mut self,
        index: usize,
        track_id: &TrackId,
        playable: bool,
        modifiers: Modifiers,
        panel_page: Option<&Page>,
        cx: &mut Context<Self>,
    ) {
        if modifiers.secondary() || modifiers.shift {
            let in_panel = panel_page.is_some();
            let (first, rows) = if let Some(page) = panel_page {
                let Some(panel) = self
                    .published_side_panel()
                    .filter(|panel| panel.page() == *page)
                else {
                    return;
                };
                (0, panel.tracks().map(|track| track.id.clone()).collect())
            } else {
                shown_tracks(&self.catalog_view)
            };
            if !matches!(&self.selection, Selection::Tracks { in_panel: here, .. } if *here == in_panel)
            {
                self.selection = Selection::Tracks {
                    in_panel,
                    rows: RowSelection::default(),
                };
            }
            if let Selection::Tracks { rows: selected, .. } = &mut self.selection {
                selected.click(&rows, first, index, modifiers.shift);
            }
        } else {
            self.clear_selection();
            if playable {
                self.dispatch(AppCommand::Playback(PlaybackCommand::PlayTrackNow(
                    track_id.clone(),
                )));
            }
        }
        cx.notify();
    }

    /// A click on row `index` of the album grid or the artist list, `page`
    /// its album or artist: Ctrl/Cmd toggles it, Shift extends the selection
    /// from the anchor; a plain click clears the selection and opens it.
    pub(crate) fn collection_clicked(
        &mut self,
        index: usize,
        page: Page,
        modifiers: Modifiers,
        cx: &mut Context<Self>,
    ) {
        if !(modifiers.secondary() || modifiers.shift) {
            self.clear_selection();
            self.open_detail(page, cx);
            return;
        }
        let extend = modifiers.shift;
        match (&self.catalog_view, page) {
            (CatalogViewModel::Albums(data), Page::Album(_)) => {
                let window = &data.window;
                let rows: Vec<_> = window.rows.iter().map(|row| row.id.clone()).collect();
                if !matches!(self.selection, Selection::Albums(_)) {
                    self.selection = Selection::Albums(RowSelection::default());
                }
                if let Selection::Albums(selected) = &mut self.selection {
                    selected.click(&rows, window.metadata.visible_range.start, index, extend);
                }
            }
            (CatalogViewModel::Artists(data), Page::Artist(_)) => {
                let window = &data.window;
                let rows: Vec<_> = window.rows.iter().map(|row| row.id.clone()).collect();
                if !matches!(self.selection, Selection::Artists(_)) {
                    self.selection = Selection::Artists(RowSelection::default());
                }
                if let Selection::Artists(selected) = &mut self.selection {
                    selected.click(&rows, window.metadata.visible_range.start, index, extend);
                }
            }
            _ => return,
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests;
