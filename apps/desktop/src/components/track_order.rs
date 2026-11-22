//! Track order screen in Library care: per-track editable Disc and Track
//! numbers, optional MusicBrainz tracklist suggestion with edition
//! disambiguation, and one atomic compare-and-set save via `edit_tracks`.

mod draft;
mod view;

use std::collections::{BTreeMap, HashSet};
use std::time::{Duration, Instant};

use gpui::prelude::*;
use gpui::{App, Context, Entity, Focusable, Subscription, Task, Window};
use tape_app::{
    ReleaseTracklist, TrackDetails, TrackField, TrackOrderCandidate, TrackOrderResolution,
    resolve_tracklist_candidates,
};
use tape_core::TrackId;

use self::draft::{TrackOrderEvaluation, evaluate_rows, parse_optional_u32};
use crate::components::library_care::CareScreen;
use crate::components::text_input::{Edited, TextInput};
use crate::root::TapeRoot;

const DISCARD_WINDOW: Duration = Duration::from_secs(3);

pub(crate) struct TrackOrderScreen {
    pub(crate) key: String,
    finding_tracks: Vec<TrackId>,
    loaded: Option<Vec<TrackDetails>>,
    rows: Vec<TrackOrderRow>,
    lookup: Option<TracklistLookup>,
    /// True once the user edits any number manually so streaming results never
    /// overwrite manual typing.
    user_edited: bool,
    phase: TrackOrderPhase,
    conflicts: Vec<(TrackId, TrackField)>,
    discard_armed_at: Option<Instant>,
    _subscriptions: Vec<Subscription>,
}

struct TrackOrderRow {
    track_id: TrackId,
    was_missing: bool,
    disc_input: Entity<TextInput>,
    track_input: Entity<TextInput>,
    /// `None` when no MusicBrainz edition is applied; `Some(true)` matched;
    /// `Some(false)` unmatched by the chosen edition.
    matched: Option<bool>,
}

struct TracklistLookup {
    id: u64,
    artist: String,
    album: String,
    state: LookupState,
    releases: Vec<ReleaseTracklist>,
    candidates: Vec<TrackOrderCandidate>,
    resolution: TrackOrderResolution,
    /// Index into `candidates` currently applied to the rows.
    selected: Option<usize>,
    /// Cancels the lookup stream on drop.
    task: Option<Task<()>>,
}

enum LookupState {
    NotSearched,
    Searching,
    Done,
    Failed(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum TrackOrderPhase {
    Loading,
    Editing,
    Saving,
    Failed(String),
    Unloadable(String),
}

impl TrackOrderScreen {
    pub(crate) fn new(key: String, finding_tracks: Vec<TrackId>) -> Self {
        Self {
            key,
            finding_tracks,
            loaded: None,
            rows: Vec::new(),
            lookup: None,
            user_edited: false,
            phase: TrackOrderPhase::Loading,
            conflicts: Vec::new(),
            discard_armed_at: None,
            _subscriptions: Vec::new(),
        }
    }

    pub(crate) fn is_busy(&self) -> bool {
        matches!(
            self.phase,
            TrackOrderPhase::Loading | TrackOrderPhase::Saving
        )
    }

    pub(crate) fn is_saving(&self) -> bool {
        self.phase == TrackOrderPhase::Saving
    }

    pub(crate) fn is_composing(&self, cx: &App) -> bool {
        self.rows.iter().any(|row| {
            row.disc_input.read(cx).is_composing() || row.track_input.read(cx).is_composing()
        })
    }

    pub(crate) fn has_changes(&self, cx: &App) -> bool {
        !self.evaluate(cx).edits.is_empty()
    }

    pub(crate) fn discard_armed(&self) -> bool {
        self.discard_armed_at
            .is_some_and(|at| at.elapsed() < DISCARD_WINDOW)
    }

    pub(crate) fn arm_discard(&mut self) {
        self.discard_armed_at = Some(Instant::now());
    }

    fn set_read_only(&self, read_only: bool, cx: &mut App) {
        for row in &self.rows {
            row.disc_input
                .update(cx, |input, cx| input.set_read_only(read_only, cx));
            row.track_input
                .update(cx, |input, cx| input.set_read_only(read_only, cx));
        }
    }

    fn evaluate(&self, cx: &App) -> TrackOrderEvaluation {
        let loaded = self.loaded.as_deref().unwrap_or_default();
        let current: Vec<(&TrackId, Option<u32>, Option<u32>)> = loaded
            .iter()
            .map(|d| (&d.track.id, d.track.disc_number, d.track.track_number))
            .collect();
        let pairs: Vec<(&str, &str)> = self
            .rows
            .iter()
            .map(|row| {
                (
                    row.disc_input.read(cx).text(),
                    row.track_input.read(cx).text(),
                )
            })
            .collect();
        evaluate_rows(&current, &pairs)
    }

    fn apply_candidate(&mut self, index: usize, cx: &mut App) {
        let Some(loaded) = self.loaded.as_deref() else {
            return;
        };
        let Some(lookup) = self.lookup.as_mut() else {
            return;
        };
        let Some(candidate) = lookup.candidates.get(index).cloned() else {
            return;
        };
        lookup.selected = Some(index);
        self.user_edited = false;
        self.discard_armed_at = None;
        let multi_disc = candidate.release.disc_count > 1;
        for (row, details) in self.rows.iter_mut().zip(loaded.iter()) {
            let loaded_disc = details
                .track
                .disc_number
                .map(|n| n.to_string())
                .unwrap_or_default();
            let loaded_track = details
                .track
                .track_number
                .map(|n| n.to_string())
                .unwrap_or_default();
            match candidate.assignment_for(&row.track_id) {
                Some(assignment) => {
                    row.matched = Some(true);
                    let disc_text = if multi_disc {
                        assignment
                            .disc_number
                            .map(|n| n.to_string())
                            .unwrap_or(loaded_disc)
                    } else {
                        loaded_disc
                    };
                    row.disc_input
                        .update(cx, |input, cx| input.set_text(disc_text, cx));
                    row.track_input.update(cx, |input, cx| {
                        input.set_text(assignment.track_number.to_string(), cx)
                    });
                }
                None => {
                    row.matched = Some(false);
                    row.disc_input
                        .update(cx, |input, cx| input.set_text(loaded_disc, cx));
                    row.track_input
                        .update(cx, |input, cx| input.set_text(loaded_track, cx));
                }
            }
        }
    }

    fn revert_all(&mut self, cx: &mut App) {
        let Some(loaded) = self.loaded.as_deref() else {
            return;
        };
        if let Some(lookup) = self.lookup.as_mut() {
            lookup.selected = None;
        }
        self.user_edited = false;
        self.discard_armed_at = None;
        for (row, details) in self.rows.iter_mut().zip(loaded.iter()) {
            row.matched = None;
            let disc_text = details
                .track
                .disc_number
                .map(|n| n.to_string())
                .unwrap_or_default();
            let track_text = details
                .track
                .track_number
                .map(|n| n.to_string())
                .unwrap_or_default();
            row.disc_input
                .update(cx, |input, cx| input.set_text(disc_text, cx));
            row.track_input
                .update(cx, |input, cx| input.set_text(track_text, cx));
        }
    }

    /// Refreshes loaded tracks after an optimistic save conflict, keeping
    /// non-conflicting user edits while displaying remote updates for
    /// conflicting or untouched fields.
    fn reload_after_conflict(&mut self, details: Vec<TrackDetails>, cx: &mut App) {
        let by_id: BTreeMap<&TrackId, &TrackDetails> =
            details.iter().map(|d| (&d.track.id, d)).collect();
        let old_loaded: BTreeMap<TrackId, (Option<u32>, Option<u32>)> = self
            .loaded
            .as_deref()
            .unwrap_or_default()
            .iter()
            .map(|d| {
                (
                    d.track.id.clone(),
                    (d.track.disc_number, d.track.track_number),
                )
            })
            .collect();

        for row in &self.rows {
            let Some(fresh) = by_id.get(&row.track_id) else {
                continue;
            };
            let (old_disc, old_track) = old_loaded
                .get(&row.track_id)
                .copied()
                .unwrap_or((None, None));
            let disc_conflict = self
                .conflicts
                .iter()
                .any(|(id, field)| id == &row.track_id && *field == TrackField::DiscNumber);
            let track_conflict = self
                .conflicts
                .iter()
                .any(|(id, field)| id == &row.track_id && *field == TrackField::TrackNumber);

            let disc_edited = parse_optional_u32(row.disc_input.read(cx).text()) != Ok(old_disc);
            let track_edited = parse_optional_u32(row.track_input.read(cx).text()) != Ok(old_track);

            if disc_conflict || !disc_edited {
                let text = fresh
                    .track
                    .disc_number
                    .map(|n| n.to_string())
                    .unwrap_or_default();
                row.disc_input
                    .update(cx, |input, cx| input.set_text(text, cx));
            }
            if track_conflict || !track_edited {
                let text = fresh
                    .track
                    .track_number
                    .map(|n| n.to_string())
                    .unwrap_or_default();
                row.track_input
                    .update(cx, |input, cx| input.set_text(text, cx));
            }
        }
        let ordered: Vec<TrackDetails> = self
            .rows
            .iter()
            .filter_map(|row| by_id.get(&row.track_id).copied().cloned())
            .collect();
        self.loaded = Some(ordered);
        self.phase = TrackOrderPhase::Editing;
    }

    fn recompute_lookup(&mut self) {
        let Some(loaded) = self.loaded.as_deref() else {
            return;
        };
        let Some(lookup) = self.lookup.as_mut() else {
            return;
        };
        let tracks: Vec<_> = loaded.iter().map(|d| d.track.clone()).collect();
        let selected_mbid = lookup
            .selected
            .and_then(|i| lookup.candidates.get(i))
            .map(|c| c.release.release_mbid.clone());
        let (candidates, resolution) =
            resolve_tracklist_candidates(&tracks, lookup.releases.clone());
        lookup.selected = selected_mbid.and_then(|mbid| {
            candidates
                .iter()
                .position(|c| c.release.release_mbid == mbid)
        });
        lookup.candidates = candidates;
        lookup.resolution = resolution;
    }
}

impl TapeRoot {
    pub(super) fn care_track_order_mut(&mut self) -> Option<&mut TrackOrderScreen> {
        match &mut self.care_mut()?.screen {
            CareScreen::TrackOrder(screen) => Some(screen),
            _ => None,
        }
    }

    pub(crate) fn open_care_track_order(
        &mut self,
        key: String,
        finding_tracks: Vec<TrackId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(care) = self.care_mut() else {
            return;
        };
        let care_id = care.id;
        care.screen = CareScreen::TrackOrder(Box::new(TrackOrderScreen::new(
            key.clone(),
            finding_tracks.clone(),
        )));
        care.covers = None;

        let missing_set: HashSet<TrackId> = finding_tracks.iter().cloned().collect();
        let app = self.app_shell.clone();
        cx.spawn_in(window, async move |this, cx| {
            let details = app.album_track_order_details(finding_tracks).await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.ui_generation += 1;
                let lookup_id = this.ui_generation;
                if this.care().is_none_or(|c| c.id != care_id) {
                    return;
                }
                let still_open = matches!(
                    this.care().map(|c| &c.screen),
                    Some(CareScreen::TrackOrder(screen)) if screen.key == key
                );
                if !still_open {
                    return;
                }
                match details {
                    Ok(details) => {
                        let row_count = details.len();
                        let mut rows = Vec::with_capacity(row_count);
                        let mut subscriptions = Vec::with_capacity(row_count * 2);
                        for (index, item) in details.iter().enumerate() {
                            let disc_text = item
                                .track
                                .disc_number
                                .map(|n| n.to_string())
                                .unwrap_or_default();
                            let track_text = item
                                .track
                                .track_number
                                .map(|n| n.to_string())
                                .unwrap_or_default();
                            // Tab walks down the Track column first, then Disc.
                            let track_tab = index as isize + 1;
                            let disc_tab = (row_count + index) as isize + 1;
                            let track_input = cx.new(|cx| {
                                let mut input = TextInput::new(track_text, cx)
                                    .with_tab_index(track_tab)
                                    .with_max_chars(6);
                                input.set_placeholder("—");
                                input
                            });
                            let disc_input = cx.new(|cx| {
                                let mut input = TextInput::new(disc_text, cx)
                                    .with_tab_index(disc_tab)
                                    .with_max_chars(4);
                                input.set_placeholder("—");
                                input
                            });
                            for input in [&track_input, &disc_input] {
                                subscriptions.push(cx.subscribe(
                                    input,
                                    |this, _, _: &Edited, cx| {
                                        if let Some(screen) = this.care_track_order_mut() {
                                            screen.user_edited = true;
                                            screen.discard_armed_at = None;
                                        }
                                        cx.notify();
                                    },
                                ));
                            }
                            rows.push(TrackOrderRow {
                                track_id: item.track.id.clone(),
                                was_missing: missing_set.contains(&item.track.id),
                                disc_input,
                                track_input,
                                matched: None,
                            });
                        }
                        let first_focus = rows
                            .iter()
                            .find(|row| row.was_missing)
                            .or_else(|| rows.first())
                            .map(|row| row.track_input.read(cx).focus_handle(cx));

                        let lookup = details.first().and_then(|first| {
                            if !details
                                .iter()
                                .all(|d| d.track.album_id == first.track.album_id)
                            {
                                return None;
                            }
                            let album = first
                                .track
                                .album
                                .clone()
                                .filter(|name| !name.trim().is_empty())?;
                            let artist = first
                                .track
                                .album_artist
                                .clone()
                                .unwrap_or_else(|| first.track.artist.clone());
                            if artist.trim().is_empty() {
                                return None;
                            }
                            Some(TracklistLookup {
                                id: lookup_id,
                                artist,
                                album,
                                state: LookupState::NotSearched,
                                releases: Vec::new(),
                                candidates: Vec::new(),
                                resolution: TrackOrderResolution::NoMatch,
                                selected: None,
                                task: None,
                            })
                        });

                        if let Some(screen) = this.care_track_order_mut() {
                            screen.loaded = Some(details);
                            screen.rows = rows;
                            screen.lookup = lookup;
                            screen.phase = TrackOrderPhase::Editing;
                            screen._subscriptions = subscriptions;
                        }
                        if let Some(handle) = first_focus {
                            handle.focus(window, cx);
                        }
                    }
                    Err(error) => {
                        if let Some(screen) = this.care_track_order_mut() {
                            screen.phase = TrackOrderPhase::Unloadable(error.to_string());
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(crate) fn search_care_tracklists(&mut self, cx: &mut Context<Self>) {
        let Some(care_id) = self.care().map(|c| c.id) else {
            return;
        };
        let Some(screen) = self.care_track_order_mut() else {
            return;
        };
        if screen.is_busy() {
            return;
        }
        let expected_count = screen.loaded.as_ref().map(|d| d.len() as u32);
        let key = screen.key.clone();
        let Some(lookup) = screen.lookup.as_mut() else {
            return;
        };
        if matches!(lookup.state, LookupState::Searching) {
            return;
        }
        lookup.state = LookupState::Searching;
        lookup.releases.clear();
        lookup.candidates.clear();
        lookup.resolution = TrackOrderResolution::NoMatch;
        lookup.selected = None;
        let (lookup_id, artist, album) = (lookup.id, lookup.artist.clone(), lookup.album.clone());
        let app = self.app_shell.clone();
        let task = cx.spawn(async move |this, cx| {
            let mut results = match app.search_album_tracklists(artist, album, expected_count) {
                Ok(results) => results,
                Err(error) => {
                    let _ = this.update(cx, |this, cx| {
                        if this.care().is_some_and(|c| c.id == care_id)
                            && let Some(screen) =
                                this.care_track_order_mut().filter(|s| s.key == key)
                            && let Some(lookup) =
                                screen.lookup.as_mut().filter(|l| l.id == lookup_id)
                        {
                            lookup.state = LookupState::Failed(error.to_string());
                            cx.notify();
                        }
                    });
                    return;
                }
            };
            while let Some(item) = results.recv().await {
                let keep_going = this
                    .update(cx, |this, cx| {
                        if !this.care().is_some_and(|c| c.id == care_id) {
                            return false;
                        }
                        let Some(screen) = this.care_track_order_mut().filter(|s| s.key == key)
                        else {
                            return false;
                        };
                        let Some(lookup) = screen.lookup.as_mut().filter(|l| l.id == lookup_id)
                        else {
                            return false;
                        };
                        match item {
                            Ok(release) => {
                                lookup.releases.push(release);
                                screen.recompute_lookup();
                            }
                            Err(error) => {
                                lookup.state = LookupState::Failed(error.to_string());
                            }
                        }
                        cx.notify();
                        true
                    })
                    .unwrap_or(false);
                if !keep_going {
                    return;
                }
            }
            let _ = this.update(cx, |this, cx| {
                if !this.care().is_some_and(|c| c.id == care_id) {
                    return;
                }
                let Some(screen) = this.care_track_order_mut().filter(|s| s.key == key) else {
                    return;
                };
                let should_autofill = screen
                    .lookup
                    .as_mut()
                    .filter(|l| l.id == lookup_id)
                    .and_then(|lookup| {
                        if matches!(lookup.state, LookupState::Searching) {
                            lookup.state = LookupState::Done;
                        }
                        lookup.task = None;
                        if lookup.selected.is_none()
                            && let TrackOrderResolution::Suggested(index) = lookup.resolution
                        {
                            Some(index)
                        } else {
                            None
                        }
                    });
                if let Some(index) = should_autofill
                    && !screen.user_edited
                {
                    screen.apply_candidate(index, cx);
                }
                cx.notify();
            });
        });
        if let Some(lookup) = self
            .care_track_order_mut()
            .and_then(|s| s.lookup.as_mut())
            .filter(|l| l.id == lookup_id)
        {
            lookup.task = Some(task);
        }
        cx.notify();
    }

    pub(crate) fn save_care_track_order(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(care_id) = self.care().map(|c| c.id) else {
            return;
        };
        let Some(screen) = self.care_track_order_mut() else {
            return;
        };
        if screen.is_busy() || screen.loaded.is_none() || screen.is_composing(cx) {
            return;
        }
        let evaluation = screen.evaluate(cx);
        if !evaluation.valid || evaluation.edits.is_empty() {
            return;
        }
        screen.phase = TrackOrderPhase::Saving;
        screen.conflicts.clear();
        screen.discard_armed_at = None;
        if let Some(lookup) = screen.lookup.as_mut() {
            lookup.task = None;
            if matches!(lookup.state, LookupState::Searching) {
                lookup.state = LookupState::Done;
            }
        }
        screen.set_read_only(true, cx);
        let key = screen.key.clone();
        let finding_tracks = screen.finding_tracks.clone();
        let edits = evaluation.edits;
        let app = self.app_shell.clone();
        let session = app.session();
        cx.spawn_in(window, async move |this, cx| {
            if app.session() != session {
                return;
            }
            let outcome = app.edit_tracks(edits).await;
            let conflicts = match outcome {
                Ok(outcome) if outcome.conflicts.is_empty() => {
                    let _ = this.update_in(cx, |this, window, cx| {
                        if this.care().is_some_and(|c| c.id == care_id)
                            && matches!(
                                this.care().map(|c| &c.screen),
                                Some(CareScreen::TrackOrder(s)) if s.key == key
                            )
                        {
                            this.care_resolve(&key, window, cx);
                        }
                    });
                    return;
                }
                Ok(outcome) => outcome.conflicts,
                Err(error) => {
                    let _ = this.update(cx, |this, cx| {
                        if this.care().is_some_and(|c| c.id == care_id)
                            && let Some(screen) =
                                this.care_track_order_mut().filter(|s| s.key == key)
                        {
                            screen.phase = TrackOrderPhase::Failed(error.to_string());
                            screen.set_read_only(false, cx);
                            cx.notify();
                        }
                    });
                    return;
                }
            };
            let fresh = app.album_track_order_details(finding_tracks).await;
            let _ = this.update(cx, |this, cx| {
                if !this.care().is_some_and(|c| c.id == care_id) {
                    return;
                }
                let Some(screen) = this.care_track_order_mut().filter(|s| s.key == key) else {
                    return;
                };
                screen.conflicts = conflicts;
                match fresh {
                    Ok(details) => screen.reload_after_conflict(details, cx),
                    Err(error) => screen.phase = TrackOrderPhase::Failed(error.to_string()),
                }
                screen.set_read_only(false, cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}
