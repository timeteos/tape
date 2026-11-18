//! The selection of tracks, the same in the track list, the album page and the
//! artist page: the rows differ in layout, not in what a click does. It is a
//! selection of the rows of the view shown: the root clears it when another
//! view arrives, or the same in another order (`ListingScroll::show`).

use std::collections::BTreeMap;

use gpui::{Context, Modifiers};
use tape_app::CatalogViewModel;
use tape_core::TrackId;

use super::TapeRoot;

/// The tracks selected, by their row in the listing (Ctrl/Cmd- or
/// Shift-click), for the menu and the drag.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct Selection {
    /// By row: in the listing's order, rows no longer loaded included. It is
    /// the order a drag adds them to a tag in.
    rows: BTreeMap<usize, TrackId>,
    /// The row a Shift-click extends the selection from.
    anchor: Option<usize>,
}

impl Selection {
    pub(crate) fn contains(&self, track: &TrackId) -> bool {
        self.rows.values().any(|id| id == track)
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// The tracks, in the listing's order.
    pub(crate) fn tracks(&self) -> Vec<TrackId> {
        self.rows.values().cloned().collect()
    }

    /// A Ctrl/Cmd-click on row `index` toggles it and anchors there; a
    /// Shift-click (`extend`) selects the rows from the anchor to it. `rows`
    /// are the ids of those loaded, from row `first` of the listing: a range
    /// covering rows that are not loaded selects only the loaded ones, and a
    /// click on a row not loaded does nothing.
    fn click(&mut self, rows: &[TrackId], first: usize, index: usize, extend: bool) {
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
                if self.rows.remove(&index).is_none() {
                    self.rows.insert(index, row.clone());
                }
                self.anchor = Some(index);
            }
        }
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
        CatalogViewModel::Album(album) => (0, album.tracks.iter().map(|t| t.id.clone()).collect()),
        CatalogViewModel::Artist(artist) => (
            0,
            artist
                .albums
                .iter()
                .flat_map(|album| &album.tracks)
                .map(|track| track.id.clone())
                .collect(),
        ),
        CatalogViewModel::Albums(_) | CatalogViewModel::Artists(_) => (0, Vec::new()),
    }
}

impl TapeRoot {
    pub(crate) fn clear_selection(&mut self) {
        self.selection = Selection::default();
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
        cx: &mut Context<Self>,
    ) {
        if modifiers.secondary() || modifiers.shift {
            let (first, rows) = shown_tracks(&self.catalog_view);
            self.selection.click(&rows, first, index, modifiers.shift);
        } else {
            self.clear_selection();
            if playable {
                self.activate_track_from_view(track_id.clone());
            }
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests;
