//! The search palette, with Up and Down navigating results from the query field.

use gpui::{AppContext, Context, Window};
use tape_app::{
    AppCommand, CatalogCommand, Page, PlaybackCommand, QueueSource, SearchItem,
    SearchPaletteViewModel, SearchResultViewModel,
};

use super::TapeRoot;
use super::overlays::{Overlay, SearchPalette};
use crate::components::text_input::{Edited, TextInput};

/// Move selection by one row (`forward`: down), wrapping around at the ends.
fn move_selection(count: usize, selected: Option<usize>, forward: bool) -> Option<usize> {
    if count == 0 {
        return None;
    }
    let next = match (selected.filter(|&i| i < count), forward) {
        (None, true) => 0,
        (None, false) => count - 1,
        (Some(p), true) => (p + 1) % count,
        (Some(p), false) => (p + count - 1) % count,
    };
    Some(next)
}

/// Update the palette's local query state when the input changes, reusing the
/// root's last published `cached` answer if it already matches `text` (for
/// instance after clearing and immediately restoring a query before the worker
/// processes the empty query). Returns whether scroll should reset to row 0.
fn apply_search_text(
    query: &mut String,
    results: &mut Vec<SearchResultViewModel>,
    selected: &mut Option<usize>,
    text: &str,
    cached: &SearchPaletteViewModel,
) -> bool {
    if text.is_empty() {
        query.clear();
        results.clear();
        *selected = (!cached.history.is_empty()).then_some(0);
        true
    } else if cached.query == text {
        *query = text.to_owned();
        *results = cached.results.clone();
        *selected = (!results.is_empty()).then_some(0);
        true
    } else {
        false
    }
}

impl TapeRoot {
    /// The rows currently shown by `search`: recent history when the input is
    /// empty, query results otherwise.
    pub(crate) fn visible_search_items<'a>(
        &'a self,
        search: &'a SearchPalette,
        input_empty: bool,
    ) -> &'a [SearchResultViewModel] {
        if input_empty {
            &self.search_palette_view.history
        } else {
            &search.results
        }
    }

    /// Opens the search palette, empty (showing recent history if any). The
    /// app's answer goes back to the empty text too: it publishes only answers
    /// that differ from the last one, so typing again the text of the last
    /// session would otherwise get no answer.
    pub(crate) fn open_search_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.dispatch(AppCommand::Catalog(CatalogCommand::SearchPalette(
            String::new(),
        )));
        let selected = (!self.search_palette_view.history.is_empty()).then_some(0);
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
                query: String::new(),
                results: Vec::new(),
                selected,
                scroll: Default::default(),
                _subscription: subscription,
            }),
            window,
            cx,
        );
    }

    /// The text changed: ask for what it finds. An empty text immediately
    /// switches back to recent history; a text matching the root's cached
    /// answer restores it immediately in case requests coalesce.
    fn search_text_changed(&mut self, cx: &mut Context<Self>) {
        let cached = self.search_palette_view.clone();
        let Some(search) = self.search_mut() else {
            return;
        };
        let text = search.input.read(cx).text().to_owned();
        if apply_search_text(
            &mut search.query,
            &mut search.results,
            &mut search.selected,
            &text,
            &cached,
        ) {
            search.scroll.scroll_to_item(0);
        }
        self.dispatch(AppCommand::Catalog(CatalogCommand::SearchPalette(text)));
        cx.notify();
    }

    pub(crate) fn move_search_selection(&mut self, forward: bool, cx: &Context<Self>) {
        let history_len = self.search_palette_view.history.len();
        let Some(search) = self.search_mut() else {
            return;
        };
        let count = if search.input.read(cx).text().is_empty() {
            history_len
        } else {
            search.results.len()
        };
        search.selected = move_selection(count, search.selected, forward);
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
        let text = search.input.read(cx).text();
        let answered = text.is_empty() || search.query == text;
        if let Some(row) = search.selected.filter(|_| answered) {
            self.activate_search_row(row, window, cx);
        }
    }

    /// Runs the row: records it in search history, opens an artist, an album
    /// or a track's album, and closes the palette.
    pub(crate) fn activate_search_row(
        &mut self,
        row: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (page, title, item) = {
            let Some(search) = self.search() else {
                return;
            };
            let input_empty = search.input.read(cx).text().is_empty();
            match self.visible_search_items(search, input_empty).get(row) {
                Some(SearchResultViewModel::Artist(artist)) => (
                    Page::Artist(artist.id.clone()),
                    artist.name.clone(),
                    SearchItem::Artist(artist.id.clone()),
                ),
                Some(SearchResultViewModel::Album(album)) => (
                    Page::Album(album.id.clone()),
                    album.title.clone(),
                    SearchItem::Album(album.id.clone()),
                ),
                Some(SearchResultViewModel::Track(track)) => (
                    Page::Album(track.album_id.clone()),
                    track.album.clone().unwrap_or_default(),
                    SearchItem::Track(track.id.clone()),
                ),
                None => return,
            }
        };
        self.dispatch(AppCommand::Catalog(CatalogCommand::RecordSearchHistory(
            item,
        )));
        self.open_detail(page, title, cx);
        self.close_overlay(window, cx);
    }

    /// Clears this device's search history.
    pub(crate) fn clear_search_history(&mut self, cx: &mut Context<Self>) {
        self.dispatch(AppCommand::Catalog(CatalogCommand::ClearSearchHistory));
        cx.notify();
    }

    /// Middle click queues a track on the selected player.
    pub(crate) fn play_search_row_next(&mut self, row: usize, cx: &Context<Self>) {
        let Some(search) = self.search() else {
            return;
        };
        let input_empty = search.input.read(cx).text().is_empty();
        if let Some(SearchResultViewModel::Track(track)) =
            self.visible_search_items(search, input_empty).get(row)
        {
            let playable = match &self.remote.device {
                None => track.local,
                Some(device) => {
                    self.remote.connected
                        && track
                            .playable_on
                            .is_some_and(|id| id.to_string() == *device)
                }
            };
            if !playable || self.tracklist_view.total_count == 0 {
                return;
            }
            let id = track.id.clone();
            self.dispatch(AppCommand::Playback(PlaybackCommand::PlayNext(
                QueueSource::Track(id),
            )));
        }
    }
}

#[cfg(test)]
mod tests {
    use tape_app::{SearchArtistViewModel, SearchPaletteViewModel, SearchResultViewModel};

    use super::{apply_search_text, move_selection};

    #[test]
    fn empty_list_has_no_selection() {
        assert_eq!(move_selection(0, None, true), None);
        assert_eq!(move_selection(0, None, false), None);
    }

    #[test]
    fn selection_starts_at_either_end_and_wraps() {
        assert_eq!(move_selection(3, None, true), Some(0));
        assert_eq!(move_selection(3, None, false), Some(2));
        assert_eq!(move_selection(3, Some(0), true), Some(1));
        assert_eq!(move_selection(3, Some(2), true), Some(0));
        assert_eq!(move_selection(3, Some(0), false), Some(2));
        assert_eq!(move_selection(3, Some(2), false), Some(1));
    }

    #[test]
    fn out_of_range_selection_resets_to_an_end() {
        assert_eq!(move_selection(2, Some(5), true), Some(0));
        assert_eq!(move_selection(2, Some(5), false), Some(1));
    }

    #[test]
    fn clearing_and_restoring_query_reuses_cached_results() {
        let hit = SearchResultViewModel::Artist(SearchArtistViewModel {
            id: "artist:Radiohead".into(),
            name: "Radiohead".into(),
            artwork: None,
        });
        let cached = SearchPaletteViewModel {
            query: "radio".into(),
            results: vec![hit.clone()],
            history: vec![hit.clone()],
        };
        let mut query = "radio".to_owned();
        let mut results = vec![hit.clone()];
        let mut selected = Some(0);

        assert!(apply_search_text(
            &mut query,
            &mut results,
            &mut selected,
            "",
            &cached
        ));
        assert!(query.is_empty());
        assert!(results.is_empty());
        assert_eq!(selected, Some(0));

        // Restoring the same text before the worker publishes the empty query
        // restores the cached answer immediately instead of staying empty.
        assert!(apply_search_text(
            &mut query,
            &mut results,
            &mut selected,
            "radio",
            &cached
        ));
        assert_eq!(query, "radio");
        assert_eq!(results, vec![hit]);
        assert_eq!(selected, Some(0));
    }
}
