//! The search palette: opening, closing, the draft, the rows and their selection.

use tape_app::{AppCommand, CatalogCommand, PlaybackCommand, QueueSource, SearchPaletteViewModel};

use super::TapeRoot;
use crate::search_list::{self, Row, Section};

impl TapeRoot {
    /// Opens the search palette, empty. The app's answer goes back to the
    /// empty text too: it publishes only answers that differ from the last
    /// one, so typing again the text of the last session would otherwise
    /// get no answer.
    pub(crate) fn open_search_modal(&mut self) {
        self.reset_search();
        self.dispatch(AppCommand::Catalog(CatalogCommand::SearchPalette(
            String::new(),
        )));
        self.is_settings_modal_open = false;
        self.close_library_info_modal();
        self.is_search_modal_open = true;
    }

    /// Closes the palette and forgets what it held.
    pub(crate) fn close_search_modal(&mut self) {
        self.is_search_modal_open = false;
        self.reset_search();
    }

    fn reset_search(&mut self) {
        self.search_draft.clear();
        self.search_results = SearchPaletteViewModel::default();
        self.search_expanded = [false; 3];
        self.search_selected = None;
    }

    /// The rows the palette lists for the answer it holds.
    pub(crate) fn search_rows(&self) -> Vec<Row> {
        search_list::display_rows(
            [
                self.search_results.artists.len(),
                self.search_results.albums.len(),
                self.search_results.tracks.len(),
            ],
            self.search_expanded,
        )
    }

    /// The draft changed: ask for what it finds. An empty draft shows
    /// nothing at once.
    pub(super) fn search_draft_changed(&mut self) {
        if self.search_draft.is_empty() {
            self.search_results = SearchPaletteViewModel::default();
            self.search_expanded = [false; 3];
            self.search_selected = None;
        }
        self.dispatch(AppCommand::Catalog(CatalogCommand::SearchPalette(
            self.search_draft.clone(),
        )));
    }

    pub(crate) fn move_search_selection(&mut self, forward: bool) {
        let rows = self.search_rows();
        self.search_selected = search_list::move_selection(&rows, self.search_selected, forward);
        if let Some(row) = self.search_selected {
            self.search_scroll.scroll_to_item(row);
        }
    }

    /// Runs the row: opens an artist, an album or a track's album and
    /// closes the palette; "show more" expands its section instead.
    pub(crate) fn activate_search_row(&mut self, row: usize) {
        let Some(&row) = self.search_rows().get(row) else {
            return;
        };
        match row {
            Row::Header(_) => {}
            Row::ShowMore { section, .. } => {
                self.search_expanded[section.slot()] = true;
                // Rest on the first item that was hidden.
                let rows = self.search_rows();
                self.search_selected = rows.iter().position(|r| {
                    matches!(r, Row::Item { section: s, index }
                        if *s == section && *index == search_list::PREVIEW_ITEMS)
                });
            }
            Row::Item { section, index } => {
                match section {
                    Section::Artists => {
                        if let Some(artist) = self.search_results.artists.get(index) {
                            let id = artist.id.clone();
                            self.dispatch(AppCommand::Catalog(CatalogCommand::OpenArtist(id)));
                        }
                    }
                    Section::Albums => {
                        if let Some(album) = self.search_results.albums.get(index) {
                            let id = album.id.clone();
                            self.dispatch(AppCommand::Catalog(CatalogCommand::OpenAlbum(id)));
                        }
                    }
                    Section::Tracks => {
                        if let Some(track) = self.search_results.tracks.get(index) {
                            let command = match track.album_id.clone() {
                                Some(album) => {
                                    AppCommand::Catalog(CatalogCommand::OpenAlbum(album))
                                }
                                None => AppCommand::Catalog(CatalogCommand::OpenArtist(
                                    track.artist_id.clone(),
                                )),
                            };
                            self.dispatch(command);
                        }
                    }
                }
                self.close_search_modal();
            }
        }
    }

    /// Middle click on a track row plays it next; the app refuses a track
    /// that is not on this device. Other rows do nothing.
    pub(crate) fn play_search_row_next(&mut self, row: usize) {
        let Some(Row::Item {
            section: Section::Tracks,
            index,
        }) = self.search_rows().get(row).copied()
        else {
            return;
        };
        if let Some(track) = self.search_results.tracks.get(index) {
            let id = track.id.clone();
            self.dispatch(AppCommand::Playback(PlaybackCommand::PlayNext(
                QueueSource::Track(id),
            )));
        }
    }
}
