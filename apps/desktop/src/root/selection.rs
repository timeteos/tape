//! The track selection belongs to the catalog or the detail side panel.

use std::collections::BTreeMap;

use gpui::{Context, Modifiers};
use tape_app::{AppCommand, CatalogViewModel, Page, PlaybackCommand};
use tape_core::TrackId;

use super::TapeRoot;

/// The tracks selected, by their row in the listing (Ctrl/Cmd- or
/// Shift-click), for the menu and the drag.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct Selection {
    in_panel: bool,
    /// By row: in the listing's order, rows no longer loaded included. It is
    /// the order a drag adds them to a tag in.
    rows: BTreeMap<usize, TrackId>,
    /// The row a Shift-click extends the selection from.
    anchor: Option<usize>,
}

impl Selection {
    pub(crate) fn is_in_panel(&self) -> bool {
        self.in_panel
    }

    pub(crate) fn contains(&self, track: &TrackId, in_panel: bool) -> bool {
        self.in_panel == in_panel && self.rows.values().any(|id| id == track)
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

    /// Clears the selection if it belongs to the surface being left or updated.
    pub(crate) fn leave_track_selection_surface(&mut self, in_panel: bool) -> bool {
        if self.selection.in_panel != in_panel {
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
            if self.selection.in_panel != in_panel {
                self.clear_selection();
                self.selection.in_panel = in_panel;
            }
            self.selection.click(&rows, first, index, modifiers.shift);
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
}

#[cfg(test)]
mod tests;
