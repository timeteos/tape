//! The search palette, with Up and Down navigating results from the query field.

use gpui::{AppContext, Context, Window};
use tape_app::{AppCommand, CatalogCommand, PlaybackCommand, QueueSource, SearchPaletteViewModel};

use super::TapeRoot;
use super::overlays::{Overlay, SearchPalette};
use crate::components::text_input::{Edited, TextInput};
use crate::search_list::{self, Row, Section};

impl SearchPalette {
    /// The rows the palette lists for the answer it holds.
    pub(crate) fn rows(&self) -> Vec<Row> {
        search_list::display_rows(
            [
                self.results.artists.len(),
                self.results.albums.len(),
                self.results.tracks.len(),
            ],
            self.expanded,
        )
    }

    /// Forgets the answer shown, and what was done with it.
    pub(crate) fn clear_results(&mut self) {
        self.results = SearchPaletteViewModel::default();
        self.expanded = [false; 3];
        self.selected = None;
    }
}

impl TapeRoot {
    /// Opens the search palette, empty. The app's answer goes back to the
    /// empty text too: it publishes only answers that differ from the last
    /// one, so typing again the text of the last session would otherwise
    /// get no answer.
    pub(crate) fn open_search_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.dispatch(AppCommand::Catalog(CatalogCommand::SearchPalette(
            String::new(),
        )));
        let input = cx.new(|cx| {
            // Up and down move the selected result.
            let mut input = TextInput::new("", cx).keeping_arrows();
            input.set_placeholder("Search artists, albums and tracks");
            input
        });
        let subscription = cx.subscribe(&input, |this, _, _: &Edited, cx| {
            this.search_text_changed(cx);
        });
        self.open_overlay(
            Overlay::Search(SearchPalette {
                input,
                results: SearchPaletteViewModel::default(),
                expanded: [false; 3],
                selected: None,
                scroll: Default::default(),
                _subscription: subscription,
            }),
            window,
            cx,
        );
    }

    /// The text changed: ask for what it finds. An empty text shows nothing
    /// at once.
    fn search_text_changed(&mut self, cx: &mut Context<Self>) {
        let Some(search) = self.search_mut() else {
            return;
        };
        let text = search.input.read(cx).text().to_owned();
        if text.is_empty() {
            search.clear_results();
        }
        self.dispatch(AppCommand::Catalog(CatalogCommand::SearchPalette(text)));
        cx.notify();
    }

    pub(crate) fn move_search_selection(&mut self, forward: bool) {
        let Some(search) = self.search_mut() else {
            return;
        };
        search.selected = search_list::move_selection(&search.rows(), search.selected, forward);
        if let Some(row) = search.selected {
            search.scroll.scroll_to_item(row);
        }
    }

    /// Enter: runs the selected row. While the answer to the text typed last
    /// is on its way, the rows shown are those of an older text: Enter waits
    /// for it rather than open what the user did not search for.
    pub(crate) fn activate_selected_search_row(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(search) = self.search() else {
            return;
        };
        let answered = search.results.query == search.input.read(cx).text();
        if let Some(row) = search.selected.filter(|_| answered) {
            self.activate_search_row(row, window, cx);
        }
    }

    /// Runs the row: opens an artist, an album or a track's album and
    /// closes the palette; "show more" expands its section instead.
    pub(crate) fn activate_search_row(
        &mut self,
        row: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(search) = self.search_mut() else {
            return;
        };
        let Some(&row) = search.rows().get(row) else {
            return;
        };
        let command = match row {
            Row::Header(_) => return,
            Row::ShowMore { section, .. } => {
                search.expanded[section.slot()] = true;
                // Rest on the first item that was hidden.
                search.selected = search.rows().iter().position(|r| {
                    matches!(r, Row::Item { section: s, index }
                        if *s == section && *index == search_list::PREVIEW_ITEMS)
                });
                cx.notify();
                return;
            }
            Row::Item { section, index } => match section {
                Section::Artists => search
                    .results
                    .artists
                    .get(index)
                    .map(|artist| CatalogCommand::OpenArtist(artist.id.clone())),
                Section::Albums => search
                    .results
                    .albums
                    .get(index)
                    .map(|album| CatalogCommand::OpenAlbum(album.id.clone())),
                Section::Tracks => search
                    .results
                    .tracks
                    .get(index)
                    .map(|track| CatalogCommand::OpenAlbum(track.album_id.clone())),
            },
        };
        if let Some(command) = command {
            self.dispatch(AppCommand::Catalog(command));
        }
        self.close_overlay(window, cx);
    }

    /// Middle click on a track row plays it next; the app refuses a track
    /// that is not on this device. Other rows do nothing.
    pub(crate) fn play_search_row_next(&mut self, row: usize) {
        let Some(search) = self.search() else {
            return;
        };
        let Some(Row::Item {
            section: Section::Tracks,
            index,
        }) = search.rows().get(row).copied()
        else {
            return;
        };
        if let Some(track) = search.results.tracks.get(index) {
            let id = track.id.clone();
            self.dispatch(AppCommand::Playback(PlaybackCommand::PlayNext(
                QueueSource::Track(id),
            )));
        }
    }
}
