//! Library care: a local scan for missing info, titles that hold other
//! fields, similar spellings, covers and duplicates, shown as a filtered,
//! scrollable list of findings. Each finding is corrected, or dismissed for
//! this session, on its own card; nothing is applied without a click.
//! A finding with a fix (`Finding::fix`) is applied from its card, with the
//! value typed in the card's field when the fix has one; the others open the
//! year search, the track order screen, or a screen of their own (covers and
//! duplicate comparison, which are only compared, never removed or merged).
//! The list and its cards live in `view.rs`.

use gpui::{
    AnyWindowHandle, AppContext, Context, Entity, FocusHandle, ListAlignment, ListState,
    Subscription, Window, px,
};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use tape_app::{
    CareReport, Finding, FindingKind, Fix, TrackDetails, TrackEdit, TrackField, TrackValue,
};

use crate::components::cover_search::{CoverSearch, SearchOwner};
use crate::components::metadata_editor::EditorOrigin;
use crate::components::metadata_editor::draft::{Change, field_edits, parse};
use crate::components::text_input::{Edited, TextInput};
use crate::components::track_order::TrackOrderScreen;
use crate::root::{Overlay, TapeRoot};

mod compare;
mod view;

pub(crate) struct LibraryCare {
    /// Guards late answers: they count only for this opening.
    pub(crate) id: u64,
    report: Option<CareReport>,
    scanning: bool,
    error: Option<String>,
    filter: Filter,
    /// Findings dismissed, applied or saved this session (by key); they come
    /// back at the next scan if still true.
    done: HashSet<String>,
    /// The list's rows: indexes into the report's findings.
    shown: Vec<usize>,
    list: ListState,
    /// What each card shows, by finding key.
    cards: HashMap<String, Card>,
    pub(crate) screen: CareScreen,
    /// The missing cover finding's search.
    pub(crate) covers: Option<CoverSearch>,
    pub(crate) focus_handle: FocusHandle,
}

#[derive(Default)]
struct Card {
    expanded: bool,
    busy: bool,
    message: Option<String>,
    /// The field of a fix with a typed value, made when the card is first shown.
    input: Option<Entity<TextInput>>,
    /// Typing re-renders the card (its button depends on the text).
    _edited: Option<Subscription>,
}

/// What a card writes: the fix's own changes, then its typed edits with the
/// value typed in `text`, left out where they would not change the track.
/// `Err` when the button is disabled: the text is empty or changes nothing
/// (`""`), or is invalid.
fn fix_edits(fix: &Fix, text: &str) -> Result<Vec<TrackEdit>, &'static str> {
    let mut edits = fix.changes.clone();
    if let Some(input) = &fix.input {
        if text.trim().is_empty() {
            return Err("");
        }
        let fixed = edits.len();
        for (index, edit) in input.edits.iter().enumerate() {
            let value = match input.artists_value(index, text) {
                Some(value) => value,
                None => parse(edit.field, text)?,
            };
            if edit.before != value {
                edits.push(TrackEdit {
                    after: value,
                    ..edit.clone()
                });
            }
        }
        if edits.len() == fixed {
            return Err("");
        }
    }
    Ok(edits)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Filter {
    All,
    Titles,
    Names,
    Missing,
    Covers,
    SplitAlbums,
    Duplicates,
}

impl Filter {
    const ALL: [Filter; 7] = [
        Filter::All,
        Filter::Titles,
        Filter::Names,
        Filter::Missing,
        Filter::Covers,
        Filter::SplitAlbums,
        Filter::Duplicates,
    ];

    fn name(self) -> &'static str {
        match self {
            Filter::All => "All",
            Filter::Titles => "Titles",
            Filter::Names => "Names",
            Filter::Missing => "Missing info",
            Filter::Covers => "Covers",
            Filter::SplitAlbums => "Split albums",
            Filter::Duplicates => "Duplicates",
        }
    }

    fn matches(self, kind: FindingKind) -> bool {
        match self {
            Filter::All => true,
            Filter::Titles => matches!(
                kind,
                FindingKind::TitleFields | FindingKind::TitleNoise | FindingKind::TitleGuests
            ),
            Filter::Names => matches!(
                kind,
                FindingKind::SimilarNames | FindingKind::ArtistSort | FindingKind::SplitArtists
            ),
            Filter::Missing => matches!(
                kind,
                FindingKind::MissingInfo
                    | FindingKind::MissingYear
                    | FindingKind::MissingTrackNumber
            ),
            Filter::Covers => {
                matches!(kind, FindingKind::MissingCover | FindingKind::LowResCover)
            }
            Filter::SplitAlbums => kind == FindingKind::SplitAlbum,
            Filter::Duplicates => kind == FindingKind::Duplicates,
        }
    }
}

pub(crate) enum CareScreen {
    List,
    Finding(FindingScreen),
    TrackOrder(Box<TrackOrderScreen>),
}

/// The screen of a finding that needs one: covers and duplicate comparison.
pub(crate) struct FindingScreen {
    key: String,
    /// The finding's tracks, read when the screen opens.
    details: Option<Vec<TrackDetails>>,
    busy: bool,
    message: Option<String>,
    kind: FindingKind,
}

/// The tracks a cover is written to: those still without one for a missing
/// cover (a sync can bring covers while the screen is open), all for a
/// low-resolution one.
fn cover_targets(kind: FindingKind, details: &[TrackDetails]) -> Vec<TrackDetails> {
    details
        .iter()
        .filter(|d| kind == FindingKind::LowResCover || d.track.cover_art.is_none())
        .cloned()
        .collect()
}

impl LibraryCare {
    /// The open findings of a filter, with their index in the report.
    fn matching(&self, filter: Filter) -> impl Iterator<Item = (usize, &Finding)> {
        let findings = self.report.as_ref().map_or(&[][..], |r| &r.findings);
        findings
            .iter()
            .enumerate()
            .filter(move |(_, f)| !self.done.contains(&f.key) && filter.matches(f.kind))
    }

    fn count(&self, filter: Filter) -> usize {
        self.matching(filter).count()
    }

    /// Rows and scroll position start over: a new filter or report.
    fn rebuild(&mut self) {
        self.shown = self.matching(self.filter).map(|(index, _)| index).collect();
        self.list.reset(self.shown.len());
    }

    /// Takes the findings off the list; the rows below keep their place.
    fn dismiss(&mut self, keys: impl IntoIterator<Item = String>) {
        self.done.extend(keys);
        let Some(report) = &self.report else { return };
        for row in (0..self.shown.len()).rev() {
            if self.done.contains(&report.findings[self.shown[row]].key) {
                self.shown.remove(row);
                self.list.splice(row..row + 1, 0);
            }
        }
    }

    fn finding(&self, key: &str) -> Option<&Finding> {
        self.report.as_ref()?.findings.iter().find(|f| f.key == key)
    }

    fn screen_mut(&mut self) -> Option<&mut FindingScreen> {
        match &mut self.screen {
            CareScreen::Finding(screen) => Some(screen),
            CareScreen::List | CareScreen::TrackOrder(_) => None,
        }
    }
}

impl TapeRoot {
    pub(crate) fn open_library_care(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ui_generation += 1;
        let care = LibraryCare {
            id: self.ui_generation,
            report: None,
            scanning: false,
            error: None,
            filter: Filter::All,
            done: HashSet::new(),
            shown: Vec::new(),
            list: ListState::new(0, ListAlignment::Top, px(400.)),
            cards: HashMap::new(),
            screen: CareScreen::List,
            covers: None,
            focus_handle: cx.focus_handle(),
        };
        self.open_overlay(Overlay::Care(care), window, cx);
        self.scan_library(cx);
    }

    /// A finding is done, from a screen of its own or the editor: it leaves
    /// the list, which shows again where it was.
    pub(crate) fn care_resolve(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(care) = self.care_mut() else { return };
        care.dismiss([key.to_owned()]);
        care.screen = CareScreen::List;
        care.covers = None;
        care.focus_handle.focus(window, cx);
        cx.notify();
    }

    fn scan_library(&mut self, cx: &mut Context<Self>) {
        let Some(care) = self.care_mut() else {
            return;
        };
        // A card's write lands first: the new scan clears the cards.
        if care.scanning || care.cards.values().any(|card| card.busy) {
            return;
        }
        care.scanning = true;
        care.error = None;
        let id = care.id;
        let app = self.app_shell.clone();
        cx.spawn(async move |this, cx| {
            let report = app.scan_library().await;
            let _ = this.update(cx, |this, cx| {
                let Some(care) = this.care_mut().filter(|c| c.id == id) else {
                    return;
                };
                care.scanning = false;
                match report {
                    Ok(report) => {
                        // Findings come back at each scan.
                        care.done.clear();
                        care.cards.clear();
                        care.report = Some(report);
                        care.rebuild();
                        care.screen = CareScreen::List;
                        care.covers = None;
                    }
                    Err(error) => care.error = Some(error.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn set_care_filter(&mut self, filter: Filter, cx: &mut Context<Self>) {
        if let Some(care) = self.care_mut() {
            care.filter = filter;
            care.rebuild();
        }
        cx.notify();
    }

    /// Makes the field of the card in `row` if its fix has a typed value.
    fn ensure_care_input(&mut self, row: usize, cx: &mut Context<Self>) {
        let Some(care) = self.care() else { return };
        let Some(finding) = care
            .shown
            .get(row)
            .and_then(|&index| care.report.as_ref()?.findings.get(index))
        else {
            return;
        };
        let Some(input) = finding.fix.as_ref().and_then(|fix| fix.input.as_ref()) else {
            return;
        };
        if care
            .cards
            .get(&finding.key)
            .is_some_and(|card| card.input.is_some())
        {
            return;
        }
        let (key, value) = (finding.key.clone(), input.value.clone());
        let entity = cx.new(|cx| TextInput::new(value, cx));
        let subscription = cx.subscribe(&entity, |_, _, _: &Edited, cx| cx.notify());
        if let Some(care) = self.care_mut() {
            let card = care.cards.entry(key).or_default();
            card.input = Some(entity);
            card._edited = Some(subscription);
        }
    }

    /// Opens what corrects the finding by hand: the year search, the track
    /// order screen, or its own screen for covers and duplicates.
    fn open_care_finding(&mut self, key: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(care) = self.care_mut() else {
            return;
        };
        if care.scanning {
            return;
        }
        let Some(finding) = care.finding(&key).cloned() else {
            return;
        };
        match finding.kind {
            FindingKind::MissingYear => {
                self.open_metadata_editor(finding.tracks, EditorOrigin::CareYear(key), window, cx);
                return;
            }
            FindingKind::MissingTrackNumber => {
                self.open_care_track_order(key, finding.tracks, window, cx);
                return;
            }
            FindingKind::MissingCover | FindingKind::LowResCover | FindingKind::Duplicates => {}
            _ => return,
        }
        care.screen = CareScreen::Finding(FindingScreen {
            key: key.clone(),
            details: None,
            busy: false,
            message: None,
            kind: finding.kind,
        });
        care.covers = None;
        let id = care.id;
        let app = self.app_shell.clone();
        cx.spawn(async move |this, cx| {
            let details = app.track_details(finding.tracks.clone()).await;
            let _ = this.update(cx, |this, cx| {
                this.ui_generation += 1;
                let search_id = this.ui_generation;
                let Some(care) = this.care_mut().filter(|c| c.id == id) else {
                    return;
                };
                // Reopened before the answer: the first answer fills the screen.
                let Some(screen) = care
                    .screen_mut()
                    .filter(|s| s.key == key && s.details.is_none())
                else {
                    return;
                };
                let mut search = None;
                match details {
                    Ok(details) => {
                        // Opening a cover screen is the request to search.
                        if finding.kind != FindingKind::Duplicates
                            && let Some(first) = details.first()
                        {
                            let current = details.iter().find_map(|d| d.track.cover_art);
                            search = Some((
                                CoverSearch::new(
                                    search_id,
                                    first.track.album_credit().to_owned(),
                                    Some(first.track.album.clone().unwrap_or_default()),
                                    details.len(),
                                    details.iter().find_map(|d| d.artwork.clone()),
                                    current.is_some(),
                                ),
                                current,
                            ));
                        }
                        screen.details = Some(details);
                    }
                    Err(error) => screen.message = Some(error.to_string()),
                }
                if let Some((search, current)) = search {
                    this.start_cover_search(SearchOwner::Care, search, current, cx);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Closes Library care from any screen (✕, a click outside). A screen busy
    /// saving stays; a track order with changes asks first.
    pub(crate) fn care_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let can_close = match self.care_mut().map(|care| &mut care.screen) {
            Some(CareScreen::Finding(screen)) => !screen.busy,
            Some(CareScreen::TrackOrder(screen)) => {
                if screen.is_saving() {
                    false
                } else if screen.has_changes(cx) && !screen.discard_armed() {
                    screen.arm_discard();
                    cx.notify();
                    false
                } else {
                    true
                }
            }
            _ => true,
        };
        if can_close {
            self.close_overlay(window, cx);
        }
    }

    /// Escape: back from a screen to the list, then closes Library care.
    pub(crate) fn care_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(care) = self.care_mut() else {
            return;
        };
        match &mut care.screen {
            CareScreen::Finding(screen) if screen.busy => {}
            CareScreen::Finding(_) => {
                care.screen = CareScreen::List;
                care.covers = None;
                care.focus_handle.focus(window, cx);
                cx.notify();
            }
            CareScreen::TrackOrder(screen) => {
                if screen.is_composing(cx) || screen.is_saving() {
                    return;
                }
                if !screen.has_changes(cx) || screen.discard_armed() {
                    care.screen = CareScreen::List;
                    care.covers = None;
                    care.focus_handle.focus(window, cx);
                } else {
                    screen.arm_discard();
                }
                cx.notify();
            }
            CareScreen::List => self.close_overlay(window, cx),
        }
    }

    /// Writes the card's fix with the typed value, all or nothing.
    fn apply_care_fix(&mut self, key: String, cx: &mut Context<Self>) {
        let Some(care) = self.care_mut().filter(|care| !care.scanning) else {
            return;
        };
        let id = care.id;
        let Some(fix) = care.finding(&key).and_then(|f| f.fix.as_ref()) else {
            return;
        };
        let text = care
            .cards
            .get(&key)
            .and_then(|card| card.input.as_ref())
            .map(|input| input.read(cx).text().to_owned())
            .unwrap_or_default();
        let Ok(changes) = fix_edits(fix, &text) else {
            return;
        };
        let card = care.cards.entry(key.clone()).or_default();
        if card.busy {
            return;
        }
        card.busy = true;
        card.message = None;
        let app = self.app_shell.clone();
        let session = app.session();
        cx.spawn(async move |this, cx| {
            if app.session() != session {
                return;
            }
            let outcome = app.edit_tracks(changes.clone()).await;
            let _ = this.update(cx, |this, cx| {
                this.finish_care_fix(id, key, changes, outcome.map(|o| o.conflicts.is_empty()));
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn finish_care_fix(
        &mut self,
        id: u64,
        key: String,
        changes: Vec<tape_app::TrackEdit>,
        outcome: tape_app::AppResult<bool>,
    ) {
        let Some(care) = self.care_mut().filter(|c| c.id == id) else {
            return;
        };
        let card = care.cards.entry(key.clone()).or_default();
        card.busy = false;
        match outcome {
            Ok(true) => {
                // Tracks that got a number no longer lack one.
                let filled: HashSet<_> = changes
                    .iter()
                    .filter(|change| {
                        matches!(
                            (&change.before, &change.after),
                            (
                                TrackValue::TrackNumber(None),
                                TrackValue::TrackNumber(Some(_))
                            )
                        )
                    })
                    .map(|change| change.track.clone())
                    .collect();
                let mut done = vec![key];
                if let Some(report) = &mut care.report {
                    for finding in &mut report.findings {
                        if finding.kind == FindingKind::MissingTrackNumber
                            && finding.tracks.iter().any(|track| filled.contains(track))
                        {
                            finding.tracks.retain(|track| !filled.contains(track));
                            finding.reason =
                                format!("{} track(s) without track number", finding.tracks.len());
                            if finding.tracks.is_empty() {
                                done.push(finding.key.clone());
                            }
                        }
                    }
                }
                care.dismiss(done);
            }
            Ok(false) => {
                card.message = Some(
                    "These tracks changed since the scan; nothing was written. Scan again."
                        .to_owned(),
                )
            }
            Err(error) => card.message = Some(error.to_string()),
        }
    }

    /// Places the image, then gives it to the finding's tracks
    /// (`cover_targets`).
    fn apply_care_cover(&mut self, path: PathBuf, window: AnyWindowHandle, cx: &mut Context<Self>) {
        let Some(care) = self.care_mut() else {
            return;
        };
        let id = care.id;
        let Some(screen) = care.screen_mut().filter(|s| !s.busy) else {
            return;
        };
        let Some(details) = screen.details.clone() else {
            return;
        };
        let targets = cover_targets(screen.kind, &details);
        screen.busy = true;
        screen.message = None;
        let key = screen.key.clone();
        let app = self.app_shell.clone();
        let session = app.session();
        cx.spawn(async move |this, cx| {
            if app.session() != session {
                return;
            }
            let outcome = match app.prepare_cover(path).await {
                Ok(value) => {
                    if app.session() != session {
                        return;
                    }
                    let edits = field_edits(&targets, TrackField::Cover, &Change::Set(value));
                    if edits.is_empty() {
                        Ok(true)
                    } else {
                        app.edit_tracks(edits)
                            .await
                            .map(|outcome| outcome.conflicts.is_empty())
                    }
                }
                Err(error) => Err(error),
            };
            let _ = window.update(cx, |_, window, cx| {
                let _ = this.update(cx, |this, cx| {
                    this.finish_care_cover(id, &key, outcome, window, cx);
                    cx.notify();
                });
            });
        })
        .detach();
        cx.notify();
    }

    /// After a cover write from the finding's screen: done, or a message.
    fn finish_care_cover(
        &mut self,
        id: u64,
        key: &str,
        outcome: tape_app::AppResult<bool>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(care) = self.care_mut().filter(|c| c.id == id) else {
            return;
        };
        let Some(screen) = care.screen_mut().filter(|s| s.key == key) else {
            return;
        };
        screen.busy = false;
        match outcome {
            Ok(true) => self.care_resolve(key, window, cx),
            Ok(false) => {
                screen.message = Some(
                    "These tracks changed since the scan; nothing was written. Scan again."
                        .to_owned(),
                )
            }
            Err(error) => screen.message = Some(error.to_string()),
        }
    }

    fn choose_care_cover(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((id, key)) = self.care().and_then(|care| match &care.screen {
            CareScreen::Finding(screen) => Some((care.id, screen.key.clone())),
            CareScreen::List | CareScreen::TrackOrder(_) => None,
        }) else {
            return;
        };
        let window = window.window_handle();
        self.choose_image(cx, move |this, path, cx| {
            if this.care().is_some_and(|c| {
                c.id == id && matches!(&c.screen, CareScreen::Finding(screen) if screen.key == key)
            }) {
                this.apply_care_cover(path, window, cx);
            }
        });
    }
}
