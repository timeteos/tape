//! The metadata editor: one form for one track or many. Every field is
//! Keep, Set or Clear (see `draft.rs`); saving writes only what differs,
//! all-or-nothing, against the values loaded (compare-and-set).
//! The form, its selectable metadata and its messages live in `view.rs`.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use gpui::{
    App, AppContext, Context, Entity, FocusHandle, Focusable, PathPromptOptions, Subscription,
    Task, Window,
};
use tape_app::{
    AlbumYearCandidate, ArtistImageDetails, ArtistImageSlot, EditResult, TrackDetails, TrackEdit,
    TrackField, TrackValue,
};
use tape_core::{ArtistId, TrackId};

use crate::SaveEdit;
use crate::components::cover_search::{CoverSearch, SearchOwner};
use crate::components::text_input::{Edited, TextInput};
use crate::root::{Overlay, TapeRoot};

mod artists;
pub(crate) mod draft;
mod view;

use artists::ArtistsDraft;
use draft::{
    Change, CoverKind, TEXT_FIELDS, change, cover_assignments, discs, distinct, field_edits,
    initial_text, is_edited, only_missing, rename_change,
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
    /// The artists of the tracks, in rows (not when renaming an artist).
    artists: ArtistsDraft,
    /// The album-wide cover.
    cover: CoverDraft,
    /// An album of several discs: the cover of each, which overrides the
    /// album-wide one for its tracks. Empty otherwise.
    disc_covers: Vec<DiscCover>,
    /// The artist's two photos (default list photo + optional view photo),
    /// present when editing a single artist.
    artist_images: Option<EditorArtistImages>,
    /// The draft the image being chosen or searched goes to.
    cover_target: CoverTarget,
    /// Bulk: the user's choice of giving a new cover only to the tracks
    /// without one (`draft::only_missing`). Kept across reloads.
    cover_only_missing: Option<bool>,
    /// The cover screen, opened by the cover's "Edit": it replaces the form.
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
    /// One album's tracks; the panel follows them after a save.
    Album,
    /// One artist's tracks, opened via "Edit metadata…".
    ArtistTracks {
        artist: ArtistId,
    },
    /// Rename/edit one artist's name and photos.
    Artist {
        artist: ArtistId,
        name: String,
    },
    /// A Library care finding (its key), marked done once saved.
    CareYear(String),
}

impl EditorOrigin {
    fn artist_id(&self) -> Option<&ArtistId> {
        match self {
            Self::Artist { artist, .. } | Self::ArtistTracks { artist } => Some(artist),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CoverTarget {
    Album,
    Disc(usize),
    Artist(ArtistImageSlot),
}

struct EditorArtistImages {
    artist: ArtistId,
    current: ArtistImageDetails,
    default: CoverDraft,
    banner: CoverDraft,
}

impl EditorArtistImages {
    fn has_changes(&self) -> bool {
        self.default.kind() != CoverKind::Keep || self.banner.kind() != CoverKind::Keep
    }

    fn draft(&self, slot: ArtistImageSlot) -> &CoverDraft {
        match slot {
            ArtistImageSlot::Default => &self.default,
            ArtistImageSlot::Banner => &self.banner,
        }
    }

    fn draft_mut(&mut self, slot: ArtistImageSlot) -> &mut CoverDraft {
        match slot {
            ArtistImageSlot::Default => &mut self.default,
            ArtistImageSlot::Banner => &mut self.banner,
        }
    }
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
    RefreshingConflicts,
    /// Stays editable; the message is in the footer.
    Failed(String),
    /// The tracks could not be read: nothing to edit.
    Unloadable(String),
}

/// The form's state, read from the inputs.
struct Evaluation {
    changes: Vec<(TrackField, Result<Change, &'static str>)>,
    /// Renaming an artist: its new name, written by the app everywhere the
    /// artist is named (not by `edits`).
    rename: Option<String>,
    /// What saving writes, without the cover when it is an image (placed
    /// at save).
    edits: Vec<TrackEdit>,
    /// Whether saving changes the artists of a track.
    artists_changed: bool,
    /// Why the artists cannot be saved.
    artists_error: Option<String>,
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
    fn is_finishing_save(&self) -> bool {
        matches!(self.phase, Phase::Saving | Phase::RefreshingConflicts)
    }

    fn evaluate(&self, cx: &App) -> Evaluation {
        let mut changes = Vec::new();
        let mut edits = Vec::new();
        let mut rename = None;
        let mut valid = true;
        let mut artists_changed = false;
        let mut artists_error = None;
        let loaded = self.loaded.as_deref().unwrap_or_default();
        if self.has_artist_rows() {
            match self.artists.edits(loaded, cx) {
                Ok(artist_edits) => {
                    artists_changed = !artist_edits.is_empty();
                    edits.extend(artist_edits);
                }
                Err(error) => {
                    valid = false;
                    artists_error = Some(error);
                }
            }
        }
        for field in &self.fields {
            if field.field == TrackField::Title && matches!(self.origin, EditorOrigin::Album) {
                continue;
            }
            let text = field.input.read(cx).text();
            let result = match &self.origin {
                EditorOrigin::Artist { name, .. } => rename_change(name, text),
                _ => change(field.field, &field.current, text, field.cleared),
            };
            match &result {
                Ok(Change::Set(TrackValue::Artists(new)))
                    if matches!(self.origin, EditorOrigin::Artist { .. }) =>
                {
                    rename = new.first().map(|artist| artist.name.clone());
                }
                Ok(_) if matches!(self.origin, EditorOrigin::Artist { .. }) => {}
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
            let target = match slot {
                None => CoverTarget::Album,
                Some(index) => CoverTarget::Disc(index),
            };
            if self
                .draft(target)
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
            rename,
            edits,
            artists_changed,
            artists_error,
            valid,
        }
    }

    fn has_changes(&self, cx: &App) -> bool {
        let evaluation = self.evaluate(cx);
        self.has_cover_change() || !evaluation.edits.is_empty() || evaluation.rename.is_some()
    }

    fn has_cover_change(&self) -> bool {
        self.cover.kind() != CoverKind::Keep
            || self
                .disc_covers
                .iter()
                .any(|d| d.draft.kind() != CoverKind::Keep)
            || self
                .artist_images
                .as_ref()
                .is_some_and(EditorArtistImages::has_changes)
    }

    /// The draft of `target`.
    fn draft(&self, target: CoverTarget) -> Option<&CoverDraft> {
        match target {
            CoverTarget::Album => Some(&self.cover),
            CoverTarget::Disc(i) => self.disc_covers.get(i).map(|d| &d.draft),
            CoverTarget::Artist(slot) => self.artist_images.as_ref().map(|a| a.draft(slot)),
        }
    }

    fn draft_mut(&mut self, target: CoverTarget) -> Option<&mut CoverDraft> {
        match target {
            CoverTarget::Album => Some(&mut self.cover),
            CoverTarget::Disc(i) => self.disc_covers.get_mut(i).map(|d| &mut d.draft),
            CoverTarget::Artist(slot) => self.artist_images.as_mut().map(|a| a.draft_mut(slot)),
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
        self.phase == Phase::Loading || self.is_finishing_save()
    }

    fn set_read_only(&self, read_only: bool, cx: &mut App) {
        for input in self
            .artists
            .rows
            .iter()
            .flat_map(|row| [&row.name, &row.sort_name])
        {
            input.update(cx, |input, cx| input.set_read_only(read_only, cx));
        }
        for field in &self.fields {
            field.input.update(cx, |input, cx| {
                input.set_read_only(
                    read_only
                        || (field.field == TrackField::Title
                            && matches!(self.origin, EditorOrigin::Album)),
                    cx,
                )
            });
        }
    }

    /// Fills the form from freshly read tracks. `keep_typed`, after a
    /// conflict: the fields the user edited keep their text, unless in
    /// `conflicts`; every other field shows the new values.
    fn fill(&mut self, details: Vec<TrackDetails>, keep_typed: bool, cx: &mut Context<TapeRoot>) {
        if self.has_artist_rows() {
            let conflicting = self
                .conflicts
                .iter()
                .any(|(_, f)| *f == TrackField::Artists);
            let loaded = self.loaded.as_deref().unwrap_or_default();
            // Edited: it changes a track, or is not valid yet.
            let edited = !matches!(self.artists.edits(loaded, cx), Ok(edits) if edits.is_empty());
            let keep = keep_typed && !conflicting && edited;
            self.artists.load(&details, keep, cx);
        }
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
            if placeholder.is_empty() && field.field == TrackField::AlbumArtistSortName {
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
            EditorOrigin::Album => discs(details.iter().map(|d| d.track.disc_number)),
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
            .enumerate()
            .filter(|&(_, &field)| {
                if artist_rename {
                    field == TrackField::Artists
                } else if lookup_year {
                    field == TrackField::Year
                } else {
                    field != TrackField::Artists
                }
            })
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
            TrackField::Artists
        } else if lookup_year {
            TrackField::Year
        } else if tracks.len() == 1 && !matches!(origin, EditorOrigin::Album) {
            TrackField::Title
        } else {
            TrackField::Album
        };
        let first_input = fields
            .iter()
            .find(|f| f.field == first)
            .map(|field| field.input.read(cx).focus_handle(cx));

        // From Library care, care stays under the editor.
        let artist_images = origin
            .artist_id()
            .cloned()
            .map(|artist| EditorArtistImages {
                artist,
                current: ArtistImageDetails::default(),
                default: CoverDraft::Keep,
                banner: CoverDraft::Keep,
            });
        let editor = MetadataEditor {
            id,
            tracks: tracks.clone(),
            origin: origin.clone(),
            loaded: None,
            fields,
            artists: ArtistsDraft::new(),
            cover: CoverDraft::Keep,
            disc_covers: Vec::new(),
            artist_images,
            cover_target: CoverTarget::Album,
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
            let artist_id = origin.artist_id().cloned();
            let details = match &origin {
                EditorOrigin::Artist { name, .. } => app.artist_credit_details(name.clone()).await,
                _ => app.track_details(tracks).await,
            };
            let artist_img = match artist_id {
                Some(artist_id) => app.artist_image_details(artist_id).await.ok(),
                None => None,
            };
            let _ = this.update(cx, |this, cx| {
                let Some(editor) = this.editor_mut().filter(|e| e.id == id) else {
                    return;
                };
                if let (Some(slot), Some(current)) = (&mut editor.artist_images, artist_img) {
                    slot.current = current;
                }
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
                                Some((first.album_credit().to_owned(), album))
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
        if editor.is_composing(cx) {
            return;
        }
        if editor.is_finishing_save() {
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
        if editor.is_composing(cx) {
            return;
        }
        let evaluation = editor.evaluate(cx);
        // Each new image with the tracks it goes to, the album-wide one first.
        let images: Vec<(CoverTarget, PathBuf, Vec<TrackDetails>)> = editor
            .cover_assignments()
            .into_iter()
            .filter_map(|(slot, tracks)| {
                let target = match slot {
                    None => CoverTarget::Album,
                    Some(index) => CoverTarget::Disc(index),
                };
                match editor.draft(target) {
                    Some(CoverDraft::Image { path, .. }) => Some((target, path.clone(), tracks)),
                    _ => None,
                }
            })
            .collect();
        let artist_image_changes: Vec<(ArtistId, ArtistImageSlot, Option<PathBuf>)> = editor
            .artist_images
            .as_ref()
            .map(|images| {
                // If this save renames the artist, apply photo updates to the new artist id.
                let target_artist = match (&editor.origin, &evaluation.rename) {
                    (EditorOrigin::Artist { name, .. }, Some(new)) if new != name => {
                        ArtistId(format!("artist:{new}"))
                    }
                    _ => images.artist.clone(),
                };
                let mut changes = Vec::new();
                for slot in [ArtistImageSlot::Default, ArtistImageSlot::Banner] {
                    match images.draft(slot) {
                        CoverDraft::Keep => {}
                        CoverDraft::Clear => changes.push((target_artist.clone(), slot, None)),
                        CoverDraft::Image { path, .. } => {
                            changes.push((target_artist.clone(), slot, Some(path.clone())))
                        }
                    }
                }
                changes
            })
            .unwrap_or_default();
        if !evaluation.valid
            || (evaluation.edits.is_empty()
                && evaluation.rename.is_none()
                && images.is_empty()
                && artist_image_changes.is_empty())
        {
            return;
        }
        editor.phase = Phase::Saving;
        editor.conflicts.clear();
        editor.discard_armed_at = None;
        editor.set_read_only(true, cx);
        let (id, tracks) = (editor.id, editor.tracks.clone());
        let origin = editor.origin.clone();
        let mut edits = evaluation.edits;
        let rename = evaluation.rename;
        let app = self.app_shell.clone();
        let session = app.session();
        cx.spawn_in(window, async move |this, cx| {
            if app.session() != session {
                return;
            }
            for (target, path, tracks) in images {
                match app.prepare_cover(path).await {
                    Ok(value) => {
                        edits.extend(field_edits(&tracks, TrackField::Cover, &Change::Set(value)))
                    }
                    Err(error) => {
                        let _ = this.update(cx, |this, cx| {
                            if let Some(editor) = this.editor_mut().filter(|e| e.id == id) {
                                if let Some(draft) = editor.draft_mut(target) {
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
            let outcome = if let (EditorOrigin::Artist { name, .. }, Some(new)) = (&origin, rename)
            {
                app.rename_artist(name.clone(), new)
                    .await
                    .map(|_| EditResult::default())
            } else if edits.is_empty() {
                Ok(EditResult::default())
            } else {
                app.edit_tracks(edits).await
            };
            let conflicts = match outcome {
                Ok(outcome) if outcome.conflicts.is_empty() => {
                    for (artist, slot, image) in artist_image_changes {
                        if let Err(error) = app.set_artist_image(artist, slot, image).await {
                            let _ = this.update(cx, |this, cx| {
                                if let Some(editor) = this.editor_mut().filter(|e| e.id == id) {
                                    if let Some(draft) = editor.draft_mut(CoverTarget::Artist(slot))
                                    {
                                        *draft = CoverDraft::Keep;
                                    }
                                    editor.phase =
                                        Phase::Failed(format!("Artist photo not saved: {error}"));
                                    editor.set_read_only(false, cx);
                                    cx.notify();
                                }
                            });
                            return;
                        }
                    }
                    let _ = this.update_in(cx, |this, window, cx| {
                        if this.editor().is_some_and(|e| e.id == id) {
                            this.finish_edit(window, cx);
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
            let _ = this.update(cx, |this, cx| {
                if let Some(editor) = this.editor_mut().filter(|e| e.id == id) {
                    editor.phase = Phase::RefreshingConflicts;
                    cx.notify();
                }
            });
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
    fn finish_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.editor() else {
            return;
        };
        let origin = editor.origin.clone();
        self.close_overlay(window, cx);
        match origin {
            EditorOrigin::CareYear(key) => self.care_resolve(&key, window, cx),
            // The edit can move the rows selected: the selection is of rows.
            EditorOrigin::Library
            | EditorOrigin::Album
            | EditorOrigin::ArtistTracks { .. }
            | EditorOrigin::Artist { .. } => self.clear_selection(),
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

    /// Asks for an image file for `target`.
    fn choose_cover_file(&mut self, target: CoverTarget, cx: &mut Context<Self>) {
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
                // Chosen from the cover screen, it is done.
                editor.covers = None;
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

    /// Searches artwork online for `target` (album cover, disc cover, or artist photo).
    fn open_editor_cover_search(&mut self, target: CoverTarget, cx: &mut Context<Self>) {
        let album = self.editor_text(TrackField::Album, cx).unwrap_or_default();
        let artist = self
            .editor_text(TrackField::AlbumArtist, cx)
            .or_else(|| {
                // The first of the artists typed.
                let row = self.editor()?.artists.rows.first()?;
                let name = row.name.read(cx).text().trim();
                (!name.is_empty()).then(|| name.to_owned())
            })
            .unwrap_or_else(|| match self.editor().map(|e| &e.origin) {
                Some(EditorOrigin::Artist { name, .. }) => name.clone(),
                Some(EditorOrigin::ArtistTracks { artist }) => artist
                    .0
                    .strip_prefix("artist:")
                    .unwrap_or(&artist.0)
                    .to_owned(),
                _ => String::new(),
            });
        self.ui_generation += 1;
        let search_id = self.ui_generation;
        let Some(editor) = self.editor_mut() else {
            return;
        };
        editor.cover_target = target;
        let (search, current) = match target {
            CoverTarget::Artist(slot) => {
                let total_tracks = editor.loaded.as_ref().map_or(0, Vec::len);
                let (current, path) = editor
                    .artist_images
                    .as_ref()
                    .map(|images| match slot {
                        ArtistImageSlot::Default => {
                            (images.current.image, images.current.avatar_artwork.clone())
                        }
                        ArtistImageSlot::Banner => {
                            (images.current.banner, images.current.banner_artwork.clone())
                        }
                    })
                    .unwrap_or((None, None));
                (
                    CoverSearch::new(
                        search_id,
                        artist,
                        None,
                        total_tracks,
                        path,
                        current.is_some(),
                    ),
                    current,
                )
            }
            CoverTarget::Album | CoverTarget::Disc(_) => {
                let disc = match target {
                    CoverTarget::Disc(index) => editor.disc_covers.get(index).map(|d| d.disc),
                    _ => None,
                };
                let tracks: Vec<_> = editor
                    .loaded
                    .iter()
                    .flatten()
                    .filter(|d| disc.is_none_or(|disc| d.track.disc_number == disc))
                    .collect();
                let current = tracks.iter().find_map(|d| d.track.cover_art);
                (
                    CoverSearch::new(
                        search_id,
                        artist,
                        Some(album),
                        tracks.len(),
                        tracks.iter().find_map(|d| d.artwork.clone()),
                        current.is_some(),
                    ),
                    current,
                )
            }
        };
        self.start_cover_search(SearchOwner::Editor, search, current, cx);
        cx.notify();
    }
}
