//! The artists field of the editor: one row per artist (ADR 0017).

use gpui::{App, AppContext, Context, Entity, Subscription};
use tape_app::{TrackDetails, TrackEdit};
use tape_core::ops::TrackArtists;

use super::draft::{ArtistsMode, artists_after, artists_edits, different_lists};
use super::{EditorOrigin, MetadataEditor};
use crate::components::text_input::{Edited, TextInput};
use crate::root::TapeRoot;

/// The Tab position of the artists, between the title and the album artist.
const TAB_INDEX: isize = 2;

impl MetadataEditor {
    /// The artists have rows, unless an artist is renamed or only the year
    /// is filled.
    pub(super) fn has_artist_rows(&self) -> bool {
        !matches!(
            self.origin,
            EditorOrigin::Artist { .. } | EditorOrigin::CareYear(_)
        )
    }

    /// Whether an input of the form has an IME composition going.
    pub(super) fn is_composing(&self, cx: &App) -> bool {
        let rows = self
            .artists
            .rows
            .iter()
            .flat_map(|row| [&row.name, &row.sort_name]);
        self.fields
            .iter()
            .map(|field| &field.input)
            .chain(rows)
            .any(|input| input.read(cx).is_composing())
    }
}

/// The name and sort name of one artist, typed.
pub(super) struct ArtistRow {
    pub(super) name: Entity<TextInput>,
    pub(super) sort_name: Entity<TextInput>,
    _subscriptions: [Subscription; 2],
}

impl ArtistRow {
    fn new(name: &str, sort_name: &str, cx: &mut Context<TapeRoot>) -> Self {
        let mut input = |text: &str, placeholder: &str| {
            let input = cx.new(|cx| {
                let mut input = TextInput::new(text.to_owned(), cx).with_tab_index(TAB_INDEX);
                input.set_placeholder(placeholder.to_owned());
                input
            });
            let subscription = cx.subscribe(&input, |this, _, _: &Edited, cx| {
                if let Some(editor) = this.editor_mut() {
                    editor.discard_armed_at = None;
                }
                cx.notify();
            });
            (input, subscription)
        };
        let (name, on_name) = input(name, "Name");
        let (sort_name, on_sort_name) = input(sort_name, "Sort name (automatic)");
        Self {
            name,
            sort_name,
            _subscriptions: [on_name, on_sort_name],
        }
    }

    fn texts<'a>(&self, cx: &'a App) -> (&'a str, &'a str) {
        (self.name.read(cx).text(), self.sort_name.read(cx).text())
    }
}

pub(super) struct ArtistsDraft {
    pub(super) mode: ArtistsMode,
    pub(super) rows: Vec<ArtistRow>,
    /// How many different lists the loaded tracks have.
    pub(super) lists: usize,
}

impl ArtistsDraft {
    pub(super) fn new() -> Self {
        Self {
            mode: ArtistsMode::Set,
            rows: Vec::new(),
            lists: 0,
        }
    }

    /// Shows the tracks as loaded: the rows of their list, or the choice
    /// among their lists when they differ. `keep_typed`: the rows stay as
    /// typed.
    pub(super) fn load(
        &mut self,
        details: &[TrackDetails],
        keep_typed: bool,
        cx: &mut Context<TapeRoot>,
    ) {
        self.lists = different_lists(details.iter().map(|details| &details.track.artists));
        if keep_typed {
            return;
        }
        match details.first() {
            Some(first) if self.lists == 1 => self.set_rows(&first.track.artists, cx),
            _ => self.keep(),
        }
    }

    /// Back to the choice among the lists.
    pub(super) fn keep(&mut self) {
        self.mode = ArtistsMode::Keep;
        self.rows.clear();
    }

    /// The rows of `artists`, for every track.
    pub(super) fn set_rows(&mut self, artists: &TrackArtists, cx: &mut Context<TapeRoot>) {
        self.mode = ArtistsMode::Set;
        self.rows = artists
            .iter()
            .map(|artist| {
                ArtistRow::new(&artist.name, artist.sort_name.as_deref().unwrap_or(""), cx)
            })
            .collect();
    }

    /// One empty row, for an artist to add to each track.
    pub(super) fn add_to_all(&mut self, cx: &mut Context<TapeRoot>) {
        self.mode = ArtistsMode::Add;
        self.rows = vec![ArtistRow::new("", "", cx)];
    }

    pub(super) fn push(&mut self, cx: &mut Context<TapeRoot>) {
        self.rows.push(ArtistRow::new("", "", cx));
    }

    pub(super) fn remove(&mut self, index: usize) {
        if index < self.rows.len() {
            self.rows.remove(index);
        }
    }

    /// Swaps a row with the one above it.
    pub(super) fn move_up(&mut self, index: usize) {
        if (1..self.rows.len()).contains(&index) {
            self.rows.swap(index, index - 1);
        }
    }

    /// The typed rows, as (name, sort name).
    pub(super) fn texts<'a>(&self, cx: &'a App) -> Vec<(&'a str, &'a str)> {
        self.rows.iter().map(|row| row.texts(cx)).collect()
    }

    /// The edits saving writes, or why it cannot.
    pub(super) fn edits(
        &self,
        details: &[TrackDetails],
        cx: &App,
    ) -> Result<Vec<TrackEdit>, String> {
        let before: Vec<_> = details
            .iter()
            .map(|details| &details.track.artists)
            .collect();
        let after = artists_after(self.mode, &self.texts(cx), &before)?;
        Ok(artists_edits(details, after))
    }
}
