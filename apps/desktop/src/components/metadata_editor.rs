//! The metadata editor: one form for one track or many. Every field is
//! Keep, Set or Clear (see `draft.rs`); saving writes only what differs,
//! all-or-nothing, against the values loaded (compare-and-set).

use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::prelude::*;
use gpui::{
    App, ClickEvent, Context, Entity, FocusHandle, Focusable, ObjectFit, PathPromptOptions,
    SharedString, Subscription, Task, Window, div, img, px, rems,
};
use tape_app::{
    AlbumYearCandidate, AppCommand, CatalogCommand, CoverCandidate, EditResult, TrackDetails,
    TrackEdit, TrackField, TrackValue,
};
use tape_core::{AlbumId, ArtistId, TrackId};

use crate::components::cover_search::{CoverSearch, OnUse, SearchOwner, render_cover_search};
use crate::components::text_input::{Edited, TextInput};
use crate::components::tooltip::Tooltip;
use crate::components::ui::{
    OnClick, card, checkbox, dialog_footer, dialog_header, field_label, ghost_icon_button, h_flex,
    link_button, modal_layer, primary_button, secondary_button, v_flex, warning_note,
};
use crate::helpers::{format_bytes, format_seconds, tracks_text};
use crate::icons::Icon;
use crate::root::{Overlay, TapeRoot};
use crate::theme::theme;
use crate::{FocusNextField, FocusPreviousField, SaveEdit};

pub(crate) mod draft;

use draft::{
    Change, CoverKind, TEXT_FIELDS, change, cover_assignments, disc_label, discs, distinct,
    field_edits, initial_text, is_edited, label, only_missing,
};

/// How long a first Escape with changes waits for the second.
const DISCARD_WINDOW: Duration = Duration::from_secs(3);

pub(crate) struct MetadataEditor {
    /// Guards late answers: they count only for this opening.
    id: u64,
    tracks: Vec<TrackId>,
    pub(crate) origin: EditorOrigin,
    /// `None` while the tracks are read.
    loaded: Option<Vec<TrackDetails>>,
    fields: Vec<FieldInput>,
    /// The album-wide cover.
    cover: CoverDraft,
    /// An album of several discs: the cover of each, which overrides the
    /// album-wide one for its tracks. Empty otherwise.
    disc_covers: Vec<DiscCover>,
    /// The draft the cover being chosen or searched goes to: `None` the
    /// album-wide one, `Some(i)` `disc_covers[i]`.
    cover_target: Option<usize>,
    /// Bulk: the user's choice of giving a new cover only to the tracks
    /// without one (`draft::only_missing`). Kept across reloads.
    cover_only_missing: Option<bool>,
    /// "Find online…": the candidates replace the form.
    pub(crate) covers: Option<CoverSearch>,
    year_lookup: Option<YearLookup>,
    phase: Phase,
    /// Fields changed elsewhere since loaded: nothing was written.
    conflicts: Vec<(TrackId, TrackField)>,
    discard_armed_at: Option<Instant>,
    focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

/// Where the editor was opened from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum EditorOrigin {
    Library,
    /// The album page: after a save, the page follows its tracks.
    Album(AlbumId),
    Artist {
        name: String,
        source: ArtistRenameOrigin,
    },
    /// A Library care finding (its key), marked done once saved.
    Care(String),
    CareYear(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ArtistRenameOrigin {
    Page(ArtistId),
    Care(String),
}

enum YearLookup {
    Searching(Task<()>),
    Complete(Result<Vec<AlbumYearCandidate>, String>),
}

struct FieldInput {
    field: TrackField,
    input: Entity<TextInput>,
    /// `draft::distinct` of the loaded tracks.
    current: Vec<(Option<String>, usize)>,
    /// Clear was clicked on a mixed field, nothing typed since.
    cleared: bool,
}

#[derive(Clone)]
enum CoverDraft {
    Keep,
    Clear,
    /// An image to place at save: a file chosen, or a candidate's image.
    Image {
        path: PathBuf,
        preview: PathBuf,
        /// Where a candidate comes from, shown under the preview.
        source: Option<String>,
    },
}

impl CoverDraft {
    fn kind(&self) -> CoverKind {
        match self {
            Self::Keep => CoverKind::Keep,
            Self::Clear => CoverKind::Clear,
            Self::Image { .. } => CoverKind::Set,
        }
    }
}

/// The cover draft of one disc of an album.
struct DiscCover {
    disc: Option<u32>,
    draft: CoverDraft,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Phase {
    Loading,
    Editing,
    Saving,
    /// Stays editable; the message is in the footer.
    Failed(String),
    /// The tracks could not be read: nothing to edit.
    Unloadable(String),
}

/// The form's state, read from the inputs.
struct Evaluation {
    changes: Vec<(TrackField, Result<Change, &'static str>)>,
    /// What saving writes, without the cover when it is an image (placed
    /// at save).
    edits: Vec<TrackEdit>,
    valid: bool,
}

impl Evaluation {
    fn change(&self, field: TrackField) -> Option<&Result<Change, &'static str>> {
        self.changes
            .iter()
            .find(|(f, _)| *f == field)
            .map(|(_, c)| c)
    }
}

impl MetadataEditor {
    fn evaluate(&self, cx: &App) -> Evaluation {
        let mut changes = Vec::new();
        let mut edits = Vec::new();
        let mut valid = true;
        let loaded = self.loaded.as_deref().unwrap_or_default();
        for field in &self.fields {
            if field.field == TrackField::Title && matches!(self.origin, EditorOrigin::Album(_)) {
                continue;
            }
            let result = change(
                field.field,
                &field.current,
                field.input.read(cx).text(),
                field.cleared,
            );
            match &result {
                Ok(Change::Set(TrackValue::Artist(new)))
                    if let EditorOrigin::Artist { name, .. } = &self.origin =>
                {
                    for details in loaded {
                        let track = &details.track;
                        for (field, before, after) in [
                            (
                                TrackField::Artist,
                                Some(track.artist.as_str()),
                                TrackValue::Artist(new.clone()),
                            ),
                            (
                                TrackField::AlbumArtist,
                                track.album_artist.as_deref(),
                                TrackValue::AlbumArtist(new.clone()),
                            ),
                        ] {
                            if before == Some(name.as_str()) {
                                edits.push(TrackEdit {
                                    track: track.id.clone(),
                                    field,
                                    before: track.field(field),
                                    after: Some(after),
                                });
                            }
                        }
                    }
                }
                Ok(change) if matches!(self.origin, EditorOrigin::CareYear(_)) => {
                    edits.extend(field_edits(
                        loaded.iter().filter(|details| details.track.year.is_none()),
                        field.field,
                        change,
                    ));
                }
                Ok(change) => edits.extend(field_edits(loaded, field.field, change)),
                Err(_) => valid = false,
            }
            changes.push((field.field, result));
        }
        for (slot, tracks) in self.cover_assignments() {
            if self
                .draft(slot)
                .is_some_and(|d| matches!(d, CoverDraft::Clear))
            {
                edits.extend(field_edits(
                    tracks.iter(),
                    TrackField::Cover,
                    &Change::Clear,
                ));
            }
        }
        Evaluation {
            changes,
            edits,
            valid,
        }
    }

    fn has_changes(&self, cx: &App) -> bool {
        self.has_cover_change() || !self.evaluate(cx).edits.is_empty()
    }

    fn has_cover_change(&self) -> bool {
        self.cover.kind() != CoverKind::Keep
            || self
                .disc_covers
                .iter()
                .any(|d| d.draft.kind() != CoverKind::Keep)
    }

    /// The draft of a slot: `None` the album-wide one, `Some(i)` a disc's.
    fn draft(&self, slot: Option<usize>) -> Option<&CoverDraft> {
        match slot {
            None => Some(&self.cover),
            Some(i) => self.disc_covers.get(i).map(|d| &d.draft),
        }
    }

    fn draft_mut(&mut self, slot: Option<usize>) -> Option<&mut CoverDraft> {
        match slot {
            None => Some(&mut self.cover),
            Some(i) => self.disc_covers.get_mut(i).map(|d| &mut d.draft),
        }
    }

    /// The tracks each cover draft that is not Keep applies to.
    fn cover_assignments(&self) -> Vec<(Option<usize>, Vec<TrackDetails>)> {
        let loaded = self.loaded.as_deref().unwrap_or_default();
        let tracks: Vec<_> = loaded
            .iter()
            .map(|d| (d.track.disc_number, d.track.cover_art.is_some()))
            .collect();
        let with_cover = tracks.iter().filter(|(_, has)| *has).count();
        let discs: Vec<_> = self
            .disc_covers
            .iter()
            .map(|d| (d.disc, d.draft.kind()))
            .collect();
        let only_missing = only_missing(with_cover, loaded.len(), self.cover_only_missing);
        cover_assignments(&tracks, self.cover.kind(), &discs, only_missing)
            .into_iter()
            .map(|(slot, indexes)| {
                (
                    slot,
                    indexes.into_iter().map(|i| loaded[i].clone()).collect(),
                )
            })
            .collect()
    }

    fn is_busy(&self) -> bool {
        matches!(self.phase, Phase::Loading | Phase::Saving)
    }

    fn set_read_only(&self, read_only: bool, cx: &mut App) {
        for field in &self.fields {
            field.input.update(cx, |input, cx| {
                input.set_read_only(
                    read_only
                        || (field.field == TrackField::Title
                            && matches!(self.origin, EditorOrigin::Album(_))),
                    cx,
                )
            });
        }
    }

    /// Fills the form from freshly read tracks. `keep_typed`, after a
    /// conflict: the fields the user edited keep their text, unless in
    /// `conflicts`; every other field shows the new values.
    fn fill(&mut self, details: Vec<TrackDetails>, keep_typed: bool, cx: &mut App) {
        for field in &mut self.fields {
            let conflicting = self.conflicts.iter().any(|(_, f)| *f == field.field);
            let keep = keep_typed
                && !conflicting
                && is_edited(
                    field.field,
                    &field.current,
                    field.input.read(cx).text(),
                    field.cleared,
                );
            field.current = match &self.origin {
                EditorOrigin::Artist { name, .. } => vec![(Some(name.clone()), details.len())],
                _ => distinct(&details, field.field),
            };
            if keep {
                continue;
            }
            field.cleared = false;
            let (text, mut placeholder) = initial_text(&field.current, details.len());
            if placeholder.is_empty()
                && matches!(
                    field.field,
                    TrackField::ArtistSortName | TrackField::AlbumArtistSortName
                )
            {
                placeholder = "Automatic when empty".into();
            }
            field.input.update(cx, |input, cx| {
                input.set_placeholder(placeholder);
                input.set_text(text, cx);
            });
        }
        let reset = self.conflicts.iter().any(|(_, f)| *f == TrackField::Cover);
        if reset {
            self.cover = CoverDraft::Keep;
        }
        let discs = match self.origin {
            EditorOrigin::Album(_) => discs(details.iter().map(|d| d.track.disc_number)),
            _ => Vec::new(),
        };
        let mut old = std::mem::take(&mut self.disc_covers);
        self.disc_covers = discs
            .into_iter()
            .map(|disc| {
                let kept = old.iter().position(|d| d.disc == disc && !reset);
                let draft = kept.map_or(CoverDraft::Keep, |i| old.swap_remove(i).draft);
                DiscCover { disc, draft }
            })
            .collect();
        self.loaded = Some(details);
    }
}

impl TapeRoot {
    /// Opens the editor on these tracks, read from the app first.
    pub(crate) fn open_metadata_editor(
        &mut self,
        tracks: Vec<TrackId>,
        origin: EditorOrigin,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let artist_rename = matches!(origin, EditorOrigin::Artist { .. });
        let lookup_year = matches!(origin, EditorOrigin::CareYear(_));
        if tracks.is_empty() && !artist_rename {
            return;
        }
        self.ui_generation += 1;
        let id = self.ui_generation;

        let mut subscriptions = Vec::new();
        let fields: Vec<FieldInput> = TEXT_FIELDS
            .iter()
            .filter(|&&field| {
                (!artist_rename || field == TrackField::Artist)
                    && (!lookup_year || field == TrackField::Year)
            })
            .enumerate()
            .map(|(index, &field)| {
                let input = cx.new(|cx| {
                    let mut input = TextInput::new("", cx).with_tab_index(index as isize + 1);
                    input.set_read_only(true, cx);
                    input
                });
                subscriptions.push(cx.subscribe(&input, move |this, _, _: &Edited, cx| {
                    if let Some(editor) = this.editor_mut() {
                        if let Some(f) = editor.fields.iter_mut().find(|f| f.field == field) {
                            f.cleared = false;
                        }
                        editor.discard_armed_at = None;
                    }
                    cx.notify();
                }));
                FieldInput {
                    field,
                    input,
                    current: Vec::new(),
                    cleared: false,
                }
            })
            .collect();
        // One track: its title first; many: the album, shared by most edits.
        let first = if artist_rename {
            TrackField::Artist
        } else if lookup_year {
            TrackField::Year
        } else if tracks.len() == 1 && !matches!(origin, EditorOrigin::Album(_)) {
            TrackField::Title
        } else {
            TrackField::Album
        };
        let first_input = fields
            .iter()
            .find(|f| f.field == first)
            .map(|field| field.input.read(cx).focus_handle(cx));

        // From Library care, care stays under the editor.
        let editor = MetadataEditor {
            id,
            tracks: tracks.clone(),
            origin: origin.clone(),
            loaded: None,
            fields,
            cover: CoverDraft::Keep,
            disc_covers: Vec::new(),
            cover_target: None,
            cover_only_missing: None,
            covers: None,
            year_lookup: None,
            phase: Phase::Loading,
            conflicts: Vec::new(),
            discard_armed_at: None,
            focus_handle: cx.focus_handle(),
            _subscriptions: subscriptions,
        };
        self.open_overlay(Overlay::Editor(editor), window, cx);
        if let Some(handle) = first_input {
            handle.focus(window, cx);
        }

        let app = self.app_shell.clone();
        cx.spawn(async move |this, cx| {
            let details = match origin {
                EditorOrigin::Artist { name, .. } => app.artist_credit_details(name).await,
                _ => app.track_details(tracks).await,
            };
            let _ = this.update(cx, |this, cx| {
                let Some(editor) = this.editor_mut().filter(|e| e.id == id) else {
                    return;
                };
                match details {
                    Ok(details) => {
                        let query = lookup_year
                            .then(|| {
                                let first = &details.first()?.track;
                                if !details.iter().all(|d| d.track.album_id == first.album_id) {
                                    return None;
                                }
                                let album =
                                    first.album.clone().filter(|name| !name.trim().is_empty())?;
                                let artist = first
                                    .album_artist
                                    .clone()
                                    .unwrap_or_else(|| first.artist.clone());
                                Some((artist, album))
                            })
                            .flatten();
                        editor.fill(details, false, cx);
                        editor.phase = Phase::Editing;
                        editor.set_read_only(false, cx);
                        if let Some((artist, album)) = query {
                            this.lookup_care_year(id, artist, album, cx);
                        }
                    }
                    Err(error) => editor.phase = Phase::Unloadable(error.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn lookup_care_year(&mut self, id: u64, artist: String, album: String, cx: &mut Context<Self>) {
        let result = self.app_shell.search_album_years(artist, album);
        let lookup = match result {
            Ok(response) => YearLookup::Searching(cx.spawn(async move |this, cx| {
                let result = response
                    .await
                    .map_err(|_| "The MusicBrainz search was interrupted".to_owned())
                    .and_then(|result| result.map_err(|error| error.to_string()));
                let _ = this.update(cx, |this, cx| {
                    if let Some(editor) = this.editor_mut().filter(|editor| editor.id == id) {
                        editor.year_lookup = Some(YearLookup::Complete(result));
                        cx.notify();
                    }
                });
            })),
            Err(error) => YearLookup::Complete(Err(error.to_string())),
        };
        if let Some(editor) = self.editor_mut().filter(|editor| editor.id == id) {
            editor.year_lookup = Some(lookup);
        }
    }

    /// Escape: closes the search for a cover, then the editor, unless it has
    /// changes, which it keeps until a second Escape.
    pub(crate) fn cancel_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.editor_mut() else {
            return;
        };
        if editor
            .fields
            .iter()
            .any(|f| f.input.read(cx).is_composing())
        {
            return;
        }
        if editor.phase == Phase::Saving {
            return;
        }
        if editor.covers.is_some() {
            editor.covers = None;
            cx.notify();
            return;
        }
        let armed = editor
            .discard_armed_at
            .is_some_and(|at| at.elapsed() < DISCARD_WINDOW);
        if armed || editor.loaded.is_none() || !editor.has_changes(cx) {
            self.close_overlay(window, cx);
        } else {
            editor.discard_armed_at = Some(Instant::now());
            cx.notify();
        }
    }

    /// A click outside or another modal may replace a clean editor.
    pub(crate) fn can_replace_editor(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(editor) = self.editor_mut() else {
            return true;
        };
        if editor.is_busy() && editor.loaded.is_some() {
            return false;
        }
        if editor.loaded.is_some() && editor.has_changes(cx) {
            editor.discard_armed_at = Some(Instant::now());
            cx.notify();
            return false;
        }
        true
    }

    fn save_edit_action(&mut self, _: &SaveEdit, window: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        self.save_metadata_edit(window, cx);
    }

    /// Places a new cover first if there is one, then writes every edit in
    /// one transaction.
    fn save_metadata_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.editor_mut() else {
            return;
        };
        if editor.is_busy() || editor.covers.is_some() || editor.loaded.is_none() {
            return;
        }
        if editor
            .fields
            .iter()
            .any(|f| f.input.read(cx).is_composing())
        {
            return;
        }
        let evaluation = editor.evaluate(cx);
        // Each new image with the tracks it goes to, the album-wide one first.
        let images: Vec<(Option<usize>, PathBuf, Vec<TrackDetails>)> = editor
            .cover_assignments()
            .into_iter()
            .filter_map(|(slot, tracks)| match editor.draft(slot) {
                Some(CoverDraft::Image { path, .. }) => Some((slot, path.clone(), tracks)),
                _ => None,
            })
            .collect();
        if !evaluation.valid || (evaluation.edits.is_empty() && images.is_empty()) {
            return;
        }
        editor.phase = Phase::Saving;
        editor.conflicts.clear();
        editor.discard_armed_at = None;
        editor.set_read_only(true, cx);
        let (id, tracks) = (editor.id, editor.tracks.clone());
        let origin = editor.origin.clone();
        let mut edits = evaluation.edits;
        let app = self.app_shell.clone();
        let session = app.session();
        cx.spawn_in(window, async move |this, cx| {
            if app.session() != session {
                return;
            }
            for (slot, path, tracks) in images {
                match app.prepare_cover(path).await {
                    Ok(value) => {
                        edits.extend(field_edits(&tracks, TrackField::Cover, &Change::Set(value)))
                    }
                    Err(error) => {
                        let _ = this.update(cx, |this, cx| {
                            if let Some(editor) = this.editor_mut().filter(|e| e.id == id) {
                                if let Some(draft) = editor.draft_mut(slot) {
                                    *draft = CoverDraft::Keep;
                                }
                                editor.phase = Phase::Failed(format!("Cover not used: {error}"));
                                editor.set_read_only(false, cx);
                                cx.notify();
                            }
                        });
                        return;
                    }
                }
            }
            if app.session() != session {
                return;
            }
            let outcome = if edits.is_empty() {
                Ok(EditResult::default())
            } else {
                app.edit_tracks(edits).await
            };
            let conflicts = match outcome {
                Ok(outcome) if outcome.conflicts.is_empty() => {
                    let _ = this.update_in(cx, |this, window, cx| {
                        if this.editor().is_some_and(|e| e.id == id) {
                            this.finish_edit(outcome, window, cx);
                        }
                    });
                    return;
                }
                Ok(outcome) => outcome.conflicts,
                Err(error) => {
                    let _ = this.update(cx, |this, cx| {
                        if let Some(editor) = this.editor_mut().filter(|e| e.id == id) {
                            editor.phase = Phase::Failed(error.to_string());
                            editor.set_read_only(false, cx);
                            cx.notify();
                        }
                    });
                    return;
                }
            };
            // Nothing was written: show the new values of what changed
            // elsewhere and keep the rest as typed.
            let details = match origin {
                EditorOrigin::Artist { name, .. } => app.artist_credit_details(name).await,
                _ => app.track_details(tracks).await,
            };
            let _ = this.update(cx, |this, cx| {
                let Some(editor) = this.editor_mut().filter(|e| e.id == id) else {
                    return;
                };
                editor.conflicts = conflicts;
                match details {
                    Ok(details) => {
                        editor.fill(details, true, cx);
                        editor.phase = Phase::Editing;
                    }
                    Err(error) => editor.phase = Phase::Failed(error.to_string()),
                }
                editor.set_read_only(false, cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// After a save without conflicts.
    fn finish_edit(&mut self, outcome: EditResult, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.editor() else {
            return;
        };
        let origin = editor.origin.clone();
        self.close_overlay(window, cx);
        match origin {
            EditorOrigin::Album(old) => {
                let mut albums: Vec<AlbumId> = Vec::new();
                for (_, album) in outcome.albums {
                    if !albums.contains(&album) {
                        albums.push(album);
                    }
                }
                let page_open = matches!(&self.catalog_view, tape_app::CatalogViewModel::Album(a) if a.id == old);
                if page_open && !albums.is_empty() && !albums.contains(&old) {
                    self.dispatch(AppCommand::Catalog(match albums.as_slice() {
                        [new] => CatalogCommand::OpenAlbum(new.clone()),
                        _ => CatalogCommand::ClosePage,
                    }));
                }
            }
            EditorOrigin::Artist {
                source: ArtistRenameOrigin::Page(id),
                ..
            } => {
                if matches!(&self.catalog_view, tape_app::CatalogViewModel::Artist(artist) if artist.id == id)
                {
                    self.dispatch(AppCommand::Catalog(CatalogCommand::ClosePage));
                }
            }
            EditorOrigin::Care(key)
            | EditorOrigin::CareYear(key)
            | EditorOrigin::Artist {
                source: ArtistRenameOrigin::Care(key),
                ..
            } => self.care_resolve(&key, window, cx),
            EditorOrigin::Library => {}
        }
    }

    /// Asks for one image file; `then` gets it, unless the dialog is
    /// cancelled.
    pub(crate) fn choose_image(
        &mut self,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, PathBuf, &mut Context<Self>) + 'static,
    ) {
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = receiver.await
                && let Some(path) = paths.into_iter().next()
            {
                let _ = this.update(cx, |this, cx| then(this, path, cx));
            }
        })
        .detach();
    }

    /// Asks for an image file for the draft `target` (`None`: the album-wide
    /// one).
    fn choose_cover_file(&mut self, target: Option<usize>, cx: &mut Context<Self>) {
        let Some(editor) = self.editor_mut() else {
            return;
        };
        editor.cover_target = target;
        let id = editor.id;
        self.choose_image(cx, move |this, path, cx| {
            if let Some(editor) = this.editor_mut().filter(|e| e.id == id)
                && let Some(draft) = editor.draft_mut(target)
            {
                *draft = CoverDraft::Image {
                    preview: path.clone(),
                    path,
                    source: None,
                };
                cx.notify();
            }
        });
    }

    /// The value typed in a field, trimmed, if the form holds one.
    fn editor_text(&self, field: TrackField, cx: &App) -> Option<String> {
        let editor = self.editor()?;
        let input = &editor.fields.iter().find(|f| f.field == field)?.input;
        let text = input.read(cx).text().trim().to_owned();
        (!text.is_empty()).then_some(text)
    }

    /// Searches covers online for the draft `target` (`None`: the
    /// album-wide one).
    fn open_editor_cover_search(&mut self, target: Option<usize>, cx: &mut Context<Self>) {
        let album = self.editor_text(TrackField::Album, cx);
        let artist = self
            .editor_text(TrackField::AlbumArtist, cx)
            .or_else(|| self.editor_text(TrackField::Artist, cx));
        let (Some(album), Some(artist)) = (album, artist) else {
            return;
        };
        self.ui_generation += 1;
        let search_id = self.ui_generation;
        if let Some(editor) = self.editor_mut() {
            editor.cover_target = target;
            editor.covers = Some(CoverSearch::new(search_id, artist, album));
        }
        self.search_covers(SearchOwner::Editor, cx);
        cx.notify();
    }

    pub(crate) fn render_metadata_editor(
        &self,
        editor: &MetadataEditor,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let t = theme();
        let count = editor.tracks.len();
        let title = match (&editor.origin, count) {
            (EditorOrigin::Album(_), _) => "Edit album".to_owned(),
            (EditorOrigin::Artist { .. }, _) => "Rename artist".to_owned(),
            (EditorOrigin::CareYear(_), _) => "Fill missing year".to_owned(),
            (_, 1) => "Edit track".to_owned(),
            (_, count) => format!("Edit {count} tracks"),
        };
        let subtitle = editor
            .loaded
            .as_ref()
            .map(|loaded| match loaded.as_slice() {
                _ if matches!(editor.origin, EditorOrigin::Artist { .. }) => format!(
                    "Update matching artist and album artist credits across {}",
                    tracks_text(loaded.len())
                ),
                [first, ..] if matches!(editor.origin, EditorOrigin::CareYear(_)) => {
                    let artist = first
                        .track
                        .album_artist
                        .as_deref()
                        .unwrap_or(&first.track.artist);
                    match &first.track.album {
                        Some(album) => {
                            format!("{album} · {artist} · {}", tracks_text(loaded.len()))
                        }
                        None => format!("{artist} · {}", tracks_text(loaded.len())),
                    }
                }
                [one] => format!("{} · {}", one.track.title, one.track.artist),
                many => match distinct(many, TrackField::Album).as_slice() {
                    [(Some(album), _)] => format!("{album} · {}", tracks_text(many.len())),
                    _ => tracks_text(many.len()),
                },
            });

        let evaluation = editor.evaluate(cx);
        let body = match (&editor.phase, &editor.covers) {
            (Phase::Unloadable(error), _) => div()
                .text_color(t.text_error)
                .child(format!("These tracks could not be read: {error}"))
                .into_any_element(),
            (_, Some(search)) => self.render_editor_covers(search, cx),
            _ => self.render_editor_form(editor, &evaluation, cx),
        };

        let card = card(640.)
            .id("metadata-editor")
            .key_context("TapeEditor")
            .track_focus(&editor.focus_handle)
            .on_action(cx.listener(Self::save_edit_action))
            .on_action(cx.listener(|_, _: &FocusNextField, window, cx| window.focus_next(cx)))
            .on_action(cx.listener(|_, _: &FocusPreviousField, window, cx| window.focus_prev(cx)))
            .child(dialog_header(title, subtitle, None))
            .child(
                div()
                    .id("editor-body")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(body),
            )
            .child(self.render_editor_footer(editor, &evaluation, cx));

        modal_layer(
            "metadata-editor-backdrop",
            card,
            Some(Box::new(cx.listener(|this, _: &ClickEvent, window, cx| {
                if this.can_replace_editor(cx) {
                    this.close_overlay(window, cx);
                }
            }))),
        )
    }

    fn render_editor_covers(
        &self,
        search: &CoverSearch,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let on_search: OnClick = Box::new(cx.listener(|this, _: &ClickEvent, _, cx| {
            this.search_covers(SearchOwner::Editor, cx);
        }));
        let on_use: OnUse = {
            let this = cx.entity().downgrade();
            Rc::new(move |index, candidate: &CoverCandidate, _, cx: &mut App| {
                let candidate = candidate.clone();
                let _ = this.update(cx, |this, cx| {
                    this.download_search_cover(
                        SearchOwner::Editor,
                        index,
                        move |this, path, cx| {
                            if let Some(editor) = this.editor_mut() {
                                if let Some(draft) = editor.draft_mut(editor.cover_target) {
                                    *draft = CoverDraft::Image {
                                        path,
                                        preview: candidate.thumbnail_path.clone(),
                                        source: Some(format!(
                                            "{} · {} · MusicBrainz {}",
                                            candidate.release_title,
                                            candidate.artist_credit,
                                            candidate.release_mbid
                                        )),
                                    };
                                }
                                editor.covers = None;
                                cx.notify();
                            }
                        },
                        cx,
                    );
                });
            })
        };
        // The disc the cover is for, if it is a disc's.
        let disc = self.editor().and_then(|editor| {
            let index = editor.cover_target?;
            editor.disc_covers.get(index).map(|d| d.disc)
        });
        v_flex()
            .gap_3()
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .child(format!(
                                "Find artwork · {} · {}{}",
                                search.album,
                                search.artist,
                                disc.map(|disc| format!(" · {}", disc_label(disc)))
                                    .unwrap_or_default()
                            )),
                    )
                    .child(link_button(
                        "editor-covers-back",
                        "Back",
                        Some(Box::new(cx.listener(|this, _: &ClickEvent, _, cx| {
                            if let Some(editor) = this.editor_mut() {
                                editor.covers = None;
                            }
                            cx.notify();
                        }))),
                    )),
            )
            .child(render_cover_search(search, on_search, on_use))
            .into_any_element()
    }

    fn render_year_lookup(
        &self,
        editor: &MetadataEditor,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let t = theme();
        let message = match &editor.year_lookup {
            Some(YearLookup::Searching(_task)) => "Searching MusicBrainz…".into(),
            Some(YearLookup::Complete(Ok(candidates))) if !candidates.is_empty() => {
                return v_flex()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .text_color(t.text_muted)
                            .child("First release years from MusicBrainz"),
                    )
                    .children(candidates.iter().enumerate().map(|(index, candidate)| {
                        let year = candidate.year.to_string();
                        let caption = if candidate.disambiguation.is_empty() {
                            format!("{} · {}", candidate.title, candidate.artist)
                        } else {
                            format!(
                                "{} ({}) · {}",
                                candidate.title, candidate.disambiguation, candidate.artist
                            )
                        };
                        h_flex()
                            .gap_2()
                            .child(secondary_button(
                                ("care-album-year", index),
                                year.clone(),
                                (!editor.is_busy()).then(|| -> OnClick {
                                    Box::new(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                        if let Some(editor) = this.editor_mut()
                                            && !editor.is_busy()
                                            && let Some(field) = editor
                                                .fields
                                                .iter_mut()
                                                .find(|f| f.field == TrackField::Year)
                                        {
                                            field.cleared = false;
                                            field.input.update(cx, |input, cx| {
                                                input.set_text(year.clone(), cx)
                                            });
                                            cx.notify();
                                        }
                                    }))
                                }),
                            ))
                            .child(div().flex_1().min_w_0().truncate().text_sm().child(caption))
                    }))
                    .into_any_element();
            }
            Some(YearLookup::Complete(Ok(_))) => {
                "MusicBrainz returned no dated results. You can enter the year manually.".into()
            }
            Some(YearLookup::Complete(Err(error))) => format!("MusicBrainz lookup failed. {error}"),
            None => return div().into_any_element(),
        };
        div()
            .text_xs()
            .text_color(t.text_muted)
            .child(message)
            .into_any_element()
    }

    fn render_editor_form(
        &self,
        editor: &MetadataEditor,
        evaluation: &Evaluation,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let t = theme();
        let field = |field: TrackField, cx: &mut Context<Self>| {
            self.render_field(editor, evaluation, field, cx)
        };
        let row = |children: Vec<gpui::AnyElement>| {
            div().flex().gap_3().children(
                children
                    .into_iter()
                    .map(|child| div().flex_1().min_w_0().child(child)),
            )
        };
        if matches!(editor.origin, EditorOrigin::Artist { .. }) {
            return field(TrackField::Artist, cx);
        }
        if matches!(editor.origin, EditorOrigin::CareYear(_)) {
            return v_flex()
                .gap_3()
                .child(field(TrackField::Year, cx))
                .child(self.render_year_lookup(editor, cx))
                .into_any_element();
        }
        let fields = v_flex()
            .flex_auto()
            .w(px(270.))
            .max_w_full()
            .min_w_0()
            .gap_2()
            .when(!matches!(editor.origin, EditorOrigin::Album(_)), |this| {
                this.child(field(TrackField::Title, cx))
            })
            .child(row(vec![
                field(TrackField::Artist, cx),
                field(TrackField::AlbumArtist, cx),
            ]))
            .child(row(vec![
                field(TrackField::ArtistSortName, cx),
                field(TrackField::AlbumArtistSortName, cx),
            ]))
            .child(field(TrackField::Album, cx))
            .child(row(vec![
                field(TrackField::TrackNumber, cx),
                field(TrackField::DiscNumber, cx),
                field(TrackField::Year, cx),
            ]));

        let info = editor
            .loaded
            .as_ref()
            .and_then(|loaded| match loaded.as_slice() {
                [one] => Some(
                    [
                        one.track
                            .duration_seconds
                            .map(|seconds| format_seconds(u64::from(seconds))),
                        Some(format!("Size: {}", format_bytes(one.track.size_bytes))),
                        Some(format!(
                            "Type: {}",
                            one.audio_properties
                                .as_ref()
                                .map(|p| p.file_type.as_str())
                                .unwrap_or("Unavailable")
                        )),
                        Some(format!(
                            "Bitrate: {}",
                            one.audio_properties
                                .as_ref()
                                .and_then(|p| p.bitrate_kbps)
                                .map(|v| format!("{v} kb/s"))
                                .unwrap_or_else(|| "Unavailable".into())
                        )),
                        Some(format!(
                            "Sample rate: {}",
                            one.audio_properties
                                .as_ref()
                                .and_then(|p| p.sample_rate_hz)
                                .map(|v| format!("{v} Hz"))
                                .unwrap_or_else(|| "Unavailable".into())
                        )),
                        Some(
                            if one.local {
                                "On this device"
                            } else {
                                "Not on this device"
                            }
                            .to_owned(),
                        ),
                    ]
                    .into_iter()
                    .flatten()
                    .collect::<Vec<_>>()
                    .join(" · "),
                ),
                _ => None,
            });

        v_flex()
            .gap_3()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_4()
                    .child(self.render_cover_column(editor, cx))
                    .child(fields),
            )
            .when(!editor.disc_covers.is_empty(), |this| {
                this.child(self.render_disc_covers(editor, cx))
            })
            .children(info.map(|info| div().text_xs().text_color(t.text_faint).child(info)))
            .into_any_element()
    }

    fn render_field(
        &self,
        editor: &MetadataEditor,
        evaluation: &Evaluation,
        field: TrackField,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let t = theme();
        let Some(input) = editor.fields.iter().find(|f| f.field == field) else {
            return div().into_any_element();
        };
        let tracks = editor.loaded.as_ref().map_or(0, Vec::len);
        let result = evaluation
            .change(field)
            .cloned()
            .unwrap_or(Ok(Change::Keep));
        let changed = !matches!(result, Ok(Change::Keep));
        let mixed = input.current.len() > 1;
        let conflict = editor.conflicts.iter().any(|(_, f)| *f == field);
        let editable = !editor.is_busy();

        let revert: Option<OnClick> = (changed && editable).then(|| -> OnClick {
            Box::new(cx.listener(move |this, _: &ClickEvent, _, cx| {
                let Some(editor) = this.editor_mut() else {
                    return;
                };
                let tracks = editor.loaded.as_ref().map_or(0, Vec::len);
                if let Some(f) = editor.fields.iter_mut().find(|f| f.field == field) {
                    f.cleared = false;
                    let (text, _) = initial_text(&f.current, tracks);
                    f.input.update(cx, |input, cx| input.set_text(text, cx));
                }
                cx.notify();
            }))
        });
        let clear: Option<OnClick> = (mixed && field.is_clearable() && !input.cleared && editable)
            .then(|| -> OnClick {
                Box::new(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    let Some(editor) = this.editor_mut() else {
                        return;
                    };
                    if let Some(f) = editor.fields.iter_mut().find(|f| f.field == field) {
                        f.cleared = true;
                        f.input.update(cx, |input, cx| input.set_text("", cx));
                    }
                    cx.notify();
                }))
            });

        let mut label_row = h_flex()
            .id(("editor-field-label", field as usize))
            .flex_wrap()
            .gap_1()
            .child(field_label(label(field)));
        if mixed {
            let lines: Vec<SharedString> = input
                .current
                .iter()
                .take(5)
                .map(|(value, count)| {
                    format!(
                        "{} · {}",
                        value.as_deref().unwrap_or("(empty)"),
                        tracks_text(*count)
                    )
                    .into()
                })
                .collect();
            label_row = label_row
                .child(
                    div()
                        .text_size(rems(11. / 16.))
                        .text_color(t.text_faint)
                        .child("Mixed"),
                )
                .tooltip(Tooltip::builder(
                    format!("{} values", input.current.len()).into(),
                    lines,
                ));
        }
        let label_row = label_row
            .child(div().flex_1())
            .children(clear.map(|on_click| {
                link_button(
                    ("editor-field-clear", field as usize),
                    "Clear",
                    Some(on_click),
                )
            }))
            .children(revert.map(|on_click| {
                link_button(
                    ("editor-field-revert", field as usize),
                    "Revert",
                    Some(on_click),
                )
            }));

        let note = match &result {
            Err(error) => Some((error.to_string(), t.text_error)),
            Ok(Change::Clear) if tracks > 1 => Some((
                format!("Will be cleared on {}", tracks_text(tracks)),
                t.text_muted,
            )),
            Ok(Change::Clear) => Some(("Will be cleared".to_owned(), t.text_muted)),
            _ if conflict => Some((
                "Changed on another device: this is the new value".to_owned(),
                t.warning,
            )),
            _ => None,
        };

        v_flex()
            .gap(px(4.))
            .child(label_row)
            .child(
                div()
                    .flex()
                    .child(div().w(px(2.)).flex_none().when(changed, |bar| {
                        bar.bg(if result.is_err() {
                            t.text_error
                        } else {
                            t.field_dirty
                        })
                    }))
                    .child(div().flex_1().min_w_0().child(input.input.clone())),
            )
            .children(note.map(|(text, color)| div().text_xs().text_color(color).child(text)))
            .into_any_element()
    }

    fn render_cover_column(
        &self,
        editor: &MetadataEditor,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let t = theme();
        let loaded = editor.loaded.as_deref().unwrap_or_default();
        let with_cover = loaded
            .iter()
            .filter(|d| d.track.cover_art.is_some())
            .count();
        let mut covers: Vec<_> = Vec::new();
        for details in loaded {
            if details.track.cover_art.is_some() && !covers.contains(&details.track.cover_art) {
                covers.push(details.track.cover_art);
            }
        }
        let caption = match &editor.cover {
            CoverDraft::Image { source, .. } => Some(match source {
                Some(source) => format!("New cover · {source}"),
                None => "New cover".to_owned(),
            }),
            CoverDraft::Clear => Some("Will be removed".to_owned()),
            CoverDraft::Keep => match covers.len() {
                0 | 1 if with_cover == loaded.len() => None,
                0 => None,
                1 => Some(format!(
                    "On {} of {}",
                    with_cover,
                    tracks_text(loaded.len())
                )),
                n => Some(format!("{n} covers")),
            },
        };
        let show_only_missing = matches!(editor.cover, CoverDraft::Image { .. })
            && with_cover > 0
            && (with_cover < loaded.len() || editor.cover_only_missing == Some(true));
        let only_missing = only_missing(with_cover, loaded.len(), editor.cover_only_missing);

        v_flex()
            .w(px(160.))
            .max_w_full()
            .flex_none()
            .gap_1()
            .children(self.render_cover_tile(editor, None, 160., caption, cx))
            .when(show_only_missing, |this| {
                this.child(
                    h_flex()
                        .id("editor-cover-only-missing")
                        .gap_1()
                        .cursor_pointer()
                        .text_xs()
                        .text_color(t.text_secondary)
                        .child(checkbox(only_missing))
                        .child(format!(
                            "Only the {} without a cover",
                            tracks_text(loaded.len() - with_cover)
                        ))
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            if let Some(editor) = this.editor_mut() {
                                editor.cover_only_missing = Some(!only_missing);
                            }
                            cx.notify();
                        })),
                )
            })
            .into_any_element()
    }

    /// The cover of `target` (`None` the selection's, `Some(i)` a disc's):
    /// the tile, its caption and its buttons.
    fn render_cover_tile(
        &self,
        editor: &MetadataEditor,
        target: Option<usize>,
        size: f32,
        caption: Option<String>,
        cx: &mut Context<Self>,
    ) -> Vec<gpui::AnyElement> {
        let t = theme();
        let editable = !editor.is_busy();
        let can_look_up = self.status_view.can_import;
        let has_album = self.editor_text(TrackField::Album, cx).is_some()
            && (self.editor_text(TrackField::AlbumArtist, cx).is_some()
                || self.editor_text(TrackField::Artist, cx).is_some());
        let draft = editor.draft(target).unwrap();
        let tracks = || {
            editor
                .loaded
                .as_deref()
                .unwrap_or_default()
                .iter()
                .filter(|d| {
                    target.is_none_or(|index| d.track.disc_number == editor.disc_covers[index].disc)
                })
        };
        let has_cover = tracks().any(|d| d.track.cover_art.is_some());
        let kind = draft.kind();
        let id = |whole: &'static str, disc: &'static str| -> gpui::ElementId {
            match target {
                None => whole.into(),
                Some(index) => (disc, index).into(),
            }
        };
        let fallback = move || {
            h_flex()
                .size_full()
                .bg(t.artwork_fallback_bg)
                .justify_center()
                .text_color(t.artwork_fallback_text)
                .when(target.is_none(), |this| this.text_xl())
                .child("♪")
                .into_any_element()
        };
        let path = match draft {
            CoverDraft::Image { preview, .. } => Some(preview.clone()),
            CoverDraft::Keep => tracks().find_map(|d| d.artwork_path.clone()),
            CoverDraft::Clear => None,
        };
        let preview = match path {
            Some(path) => img(path)
                .size_full()
                .object_fit(ObjectFit::Cover)
                .with_fallback(fallback)
                .into_any_element(),
            None => fallback(),
        };
        let choose: Option<OnClick> = editable.then(|| -> OnClick {
            Box::new(
                cx.listener(move |this, _: &ClickEvent, _, cx| this.choose_cover_file(target, cx)),
            )
        });
        let find: Option<OnClick> = (editable && has_album).then(|| -> OnClick {
            Box::new(cx.listener(move |this, _: &ClickEvent, _, cx| {
                this.open_editor_cover_search(target, cx)
            }))
        });
        let remove: Option<OnClick> = (editable
            && (has_cover || kind == CoverKind::Set)
            && kind != CoverKind::Clear)
            .then(|| -> OnClick {
                Box::new(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    if let Some(draft) = this
                        .editor_mut()
                        .and_then(|editor| editor.draft_mut(target))
                    {
                        *draft = CoverDraft::Clear;
                    }
                    cx.notify();
                }))
            });
        let revert: Option<OnClick> = (editable && kind != CoverKind::Keep).then(|| -> OnClick {
            Box::new(cx.listener(move |this, _: &ClickEvent, _, cx| {
                if let Some(draft) = this
                    .editor_mut()
                    .and_then(|editor| editor.draft_mut(target))
                {
                    *draft = CoverDraft::Keep;
                }
                cx.notify();
            }))
        });
        let tile = div()
            .size(px(size))
            .max_w_full()
            .relative()
            .rounded_md()
            .overflow_hidden()
            .when(kind == CoverKind::Clear, |this| this.opacity(0.5))
            .child(preview)
            .children(remove.map(|on_click| {
                div()
                    .absolute()
                    .top_1()
                    .right_1()
                    .rounded_sm()
                    .bg(t.bg_surface)
                    .child(ghost_icon_button(
                        id("editor-cover-remove", "editor-disc-cover-remove"),
                        Icon::Close,
                        on_click,
                    ))
                    .id(id(
                        "editor-cover-remove-tooltip",
                        "editor-disc-cover-remove-tooltip",
                    ))
                    .tooltip(Tooltip::builder("Remove cover".into(), Vec::new()))
            }));
        let mut elements = vec![tile.into_any_element()];
        elements.extend(caption.map(|caption| {
            div()
                .min_w_0()
                .line_clamp(3)
                .text_size(rems(11. / 16.))
                .text_color(t.text_muted)
                .child(caption)
                .into_any_element()
        }));
        elements.push(link_button(
            id("editor-cover-choose", "editor-disc-cover-choose"),
            "Choose image…",
            choose,
        ));
        if can_look_up {
            elements.push(
                div()
                    .id(id("editor-cover-find", "editor-disc-cover-find"))
                    .when(!has_album, |this| {
                        this.tooltip(Tooltip::builder(
                            "Needs an album and an artist".into(),
                            Vec::new(),
                        ))
                    })
                    .child(link_button(
                        id("editor-cover-find-button", "editor-disc-cover-find-button"),
                        "Find online…",
                        find,
                    ))
                    .into_any_element(),
            );
        }
        elements.extend(revert.map(|on_click| {
            link_button(
                id("editor-cover-revert", "editor-disc-cover-revert"),
                if target.is_none() {
                    "Revert cover"
                } else {
                    "Revert"
                },
                Some(on_click),
            )
        }));
        elements
    }

    /// An album of several discs: a tile per disc to give it its own cover.
    fn render_disc_covers(
        &self,
        editor: &MetadataEditor,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let t = theme();
        let tiles = editor.disc_covers.iter().enumerate().map(|(index, disc)| {
            let caption = match disc.draft {
                CoverDraft::Image { .. } => Some("New cover".to_owned()),
                CoverDraft::Clear => Some("Will be removed".to_owned()),
                CoverDraft::Keep => None,
            };
            v_flex()
                .w(px(96.))
                .flex_none()
                .gap_1()
                .child(
                    div()
                        .text_xs()
                        .text_color(t.text_secondary)
                        .child(disc_label(disc.disc)),
                )
                .children(self.render_cover_tile(editor, Some(index), 96., caption, cx))
        });
        v_flex()
            .gap_2()
            .child(field_label("Disc covers"))
            .child(div().flex().flex_wrap().gap_3().children(tiles))
            .into_any_element()
    }

    fn render_editor_footer(
        &self,
        editor: &MetadataEditor,
        evaluation: &Evaluation,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let t = theme();
        let has_changes = !evaluation.edits.is_empty() || editor.has_cover_change();
        let can_save = editor.phase == Phase::Editing || matches!(editor.phase, Phase::Failed(_));
        let can_save = can_save && editor.covers.is_none() && evaluation.valid && has_changes;

        let moved: Vec<&TrackId> = evaluation
            .edits
            .iter()
            .filter(|e| matches!(e.field, TrackField::Album | TrackField::AlbumArtist))
            .map(|e| &e.track)
            .fold(Vec::new(), |mut tracks, track| {
                if !tracks.contains(&track) {
                    tracks.push(track);
                }
                tracks
            });
        let regroup = (!moved.is_empty() && !matches!(editor.origin, EditorOrigin::Artist { .. })).then(|| {
            let album = match evaluation.change(TrackField::Album) {
                Some(Ok(Change::Set(value))) => {
                    let value = draft::display(value);
                    let mut chars = value.chars();
                    let mut label: String = chars.by_ref().take(64).collect();
                    if chars.next().is_some() {
                        label.push('…');
                    }
                    Some(label)
                },
                _ => None,
            };
            match album {
                Some(album) => format!(
                    "{} move to the album \"{album}\". Albums are grouped by album and album artist.",
                    tracks_text(moved.len())
                ),
                None => format!(
                    "{} change album. Albums are grouped by album and album artist.",
                    tracks_text(moved.len())
                ),
            }
        });

        let armed = editor
            .discard_armed_at
            .is_some_and(|at| at.elapsed() < DISCARD_WINDOW);
        let message: gpui::AnyElement = match &editor.phase {
            Phase::Failed(error) => div()
                .line_clamp(3)
                .text_color(t.text_error)
                .child(error.clone())
                .into_any_element(),
            _ if !editor.conflicts.is_empty() => warning_note(format!(
                "{} changed on another device while you edited. Nothing was saved; \
                 the form shows the new values. Save again to write your changes.",
                conflict_fields(&editor.conflicts)
            )),
            _ if armed => div()
                .text_color(t.warning)
                .child("Press Esc again to discard your changes.")
                .into_any_element(),
            _ => match regroup {
                Some(regroup) => warning_note(regroup),
                None => div()
                    .text_color(t.text_muted)
                    .child("Changes sync to your other devices.")
                    .into_any_element(),
            },
        };

        let save_label = if editor.phase == Phase::Saving {
            "Saving…"
        } else {
            "Save"
        };
        let save: Option<OnClick> = can_save.then(|| -> OnClick {
            Box::new(
                cx.listener(|this, _: &ClickEvent, window, cx| this.save_metadata_edit(window, cx)),
            )
        });
        let cancel: Option<OnClick> = (editor.phase != Phase::Saving).then(|| -> OnClick {
            Box::new(cx.listener(|this, _: &ClickEvent, window, cx| this.close_overlay(window, cx)))
        });

        let skip = (matches!(
            editor.origin,
            EditorOrigin::Care(_) | EditorOrigin::CareYear(_)
        ) && !editor.is_busy()
            && !has_changes)
            .then(|| {
                secondary_button(
                    "editor-care-skip",
                    "Skip",
                    Some(Box::new(cx.listener(|this, _: &ClickEvent, window, cx| {
                        this.close_overlay(window, cx);
                        this.care_skip(window, cx);
                    }))),
                )
            });
        dialog_footer(
            Some(message),
            [secondary_button("editor-cancel", "Cancel", cancel)]
                .into_iter()
                .chain(skip)
                .chain([primary_button("editor-save", save_label, save)]),
        )
        .pt(px(12.))
        .border_t_1()
        .border_color(t.divider)
        .into_any_element()
    }
}

fn conflict_fields(conflicts: &[(TrackId, TrackField)]) -> String {
    let mut fields: Vec<&str> = Vec::new();
    for (_, field) in conflicts {
        let name = label(*field);
        if !fields.contains(&name) {
            fields.push(name);
        }
    }
    fields.join(", ")
}
