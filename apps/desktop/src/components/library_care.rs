//! Library care: a local scan for missing info, suggested fixes, missing
//! covers and duplicates. Nothing is applied without a click; duplicates
//! are only compared (Keep both or Skip), never removed or merged.
//! The review and its selectable details live in `view.rs`.

use gpui::{
    AnyWindowHandle, Context, FocusHandle, ScrollStrategy, UniformListScrollHandle, Window,
};
use std::collections::HashSet;
use std::path::PathBuf;
use tape_app::{CareReport, Finding, FindingKind, TrackDetails, TrackField};

use crate::CareOpen;
use crate::components::cover_search::CoverSearch;
use crate::components::metadata_editor::EditorOrigin;
use crate::components::metadata_editor::draft::{Change, field_edits};
use crate::components::track_order::TrackOrderScreen;
use crate::root::{Overlay, TapeRoot};

mod view;

pub(crate) struct LibraryCare {
    /// Guards late answers: they count only for this opening.
    pub(crate) id: u64,
    report: Option<CareReport>,
    scanning: bool,
    error: Option<String>,
    /// `None`: all kinds.
    filter: Option<FindingKind>,
    /// The row selected in the filtered list.
    selected: usize,
    /// Findings kept, applied or saved this session (by key); they come
    /// back at the next scan if still true.
    done: HashSet<String>,
    pub(crate) screen: CareScreen,
    /// The missing cover finding's search.
    pub(crate) covers: Option<CoverSearch>,
    pub(crate) focus_handle: FocusHandle,
    scroll: UniformListScrollHandle,
}

pub(crate) enum CareScreen {
    List,
    Finding(FindingScreen),
    TrackOrder(Box<TrackOrderScreen>),
}

pub(crate) struct FindingScreen {
    key: String,
    /// The finding's tracks, read when the screen opens.
    details: Option<Vec<TrackDetails>>,
    busy: bool,
    message: Option<String>,
    /// Missing covers: the cover also replaces the covers some tracks got
    /// since the scan (a sync can bring them while the screen is open).
    replace_covers: bool,
}

impl LibraryCare {
    fn visible(&self) -> Vec<&Finding> {
        let Some(report) = &self.report else {
            return Vec::new();
        };
        report
            .findings
            .iter()
            .filter(|f| !self.done.contains(&f.key))
            .filter(|f| self.filter.is_none_or(|kind| matches_filter(kind, f.kind)))
            .collect()
    }

    fn count(&self, kind: Option<FindingKind>) -> usize {
        self.report.as_ref().map_or(0, |report| {
            report
                .findings
                .iter()
                .filter(|f| !self.done.contains(&f.key))
                .filter(|f| kind.is_none_or(|kind| matches_filter(kind, f.kind)))
                .count()
        })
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

fn matches_filter(filter: FindingKind, kind: FindingKind) -> bool {
    filter == kind
        || (filter == FindingKind::MissingInfo
            && matches!(
                kind,
                FindingKind::MissingYear | FindingKind::MissingTrackNumber
            ))
}

impl TapeRoot {
    pub(crate) fn open_library_care(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ui_generation += 1;
        let care = LibraryCare {
            id: self.ui_generation,
            report: None,
            scanning: false,
            error: None,
            filter: None,
            selected: 0,
            done: HashSet::new(),
            screen: CareScreen::List,
            covers: None,
            focus_handle: cx.focus_handle(),
            scroll: UniformListScrollHandle::new(),
        };
        self.open_overlay(Overlay::Care(care), window, cx);
    }

    pub(crate) fn care_resolve(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(care) = self.care_mut() {
            care.done.insert(key.to_owned());
        }
        self.care_advance(false, window, cx);
    }

    pub(crate) fn care_skip(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.care_advance(true, window, cx);
    }

    fn care_advance(&mut self, skipped: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(care) = self.care_mut() else { return };
        care.screen = CareScreen::List;
        care.covers = None;
        let index = care.selected + usize::from(skipped);
        let visible = care.visible();
        let next = visible.get(index).map(|finding| finding.key.clone());
        care.selected = index.min(visible.len().saturating_sub(1));
        care.scroll
            .scroll_to_item(care.selected, ScrollStrategy::Center);
        if let Some(next) = next {
            self.open_care_finding(next, window, cx);
        }
        cx.notify();
    }

    fn scan_library(&mut self, cx: &mut Context<Self>) {
        let Some(care) = self.care_mut() else {
            return;
        };
        if care.scanning {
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
                        care.report = Some(report);
                        care.selected = 0;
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

    /// Opens the finding: the editor for info to fill in or check without a
    /// suggestion (missing info, album credits), its screen otherwise.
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
        if finding.kind == FindingKind::MissingYear {
            self.open_metadata_editor(finding.tracks, EditorOrigin::CareYear(key), window, cx);
            return;
        }
        if finding.kind == FindingKind::MissingTrackNumber {
            self.open_care_track_order(key, finding.tracks, window, cx);
            return;
        }
        if matches!(
            finding.kind,
            FindingKind::MissingInfo | FindingKind::CheckInfo
        ) && finding.changes.is_empty()
        {
            self.open_metadata_editor(finding.tracks, EditorOrigin::Care(key), window, cx);
            return;
        }
        care.screen = CareScreen::Finding(FindingScreen {
            key: key.clone(),
            details: None,
            busy: false,
            message: None,
            replace_covers: false,
        });
        care.covers = None;
        if !finding.changes.is_empty() {
            cx.notify();
            return;
        }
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
                let Some(screen) = care.screen_mut().filter(|s| s.key == key) else {
                    return;
                };
                match details {
                    Ok(details) => {
                        if finding.kind == FindingKind::MissingCover
                            && let Some(first) = details.first()
                            && let Some(album) = first.track.album.clone()
                        {
                            let artist = (first.track.album_artist.clone())
                                .unwrap_or_else(|| first.track.artist.clone());
                            care.covers = Some(CoverSearch::new(search_id, artist, album));
                        }
                        if let Some(screen) = care.screen_mut() {
                            screen.details = Some(details);
                        }
                    }
                    Err(error) => screen.message = Some(error.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Escape: back from a finding to the list, then closes Library care.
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

    fn care_move(&mut self, down: bool, cx: &mut Context<Self>) {
        let Some(care) = self.care_mut() else {
            return;
        };
        if !matches!(care.screen, CareScreen::List) {
            return;
        }
        let count = care.visible().len();
        if count == 0 {
            return;
        }
        care.selected = if down {
            (care.selected + 1).min(count - 1)
        } else {
            care.selected.saturating_sub(1)
        };
        care.scroll
            .scroll_to_item(care.selected, ScrollStrategy::Center);
        cx.notify();
    }

    fn care_open_selected(&mut self, _: &CareOpen, window: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        let Some(care) = self.care() else {
            return;
        };
        if !matches!(care.screen, CareScreen::List) {
            return;
        }
        if let Some(key) = care.visible().get(care.selected).map(|f| f.key.clone()) {
            self.open_care_finding(key, window, cx);
        }
    }

    /// Writes the finding's suggested changes, all or nothing.
    fn apply_suggestion(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(care) = self.care_mut() else {
            return;
        };
        let id = care.id;
        let Some(key) = care.screen_mut().map(|s| s.key.clone()) else {
            return;
        };
        let Some(changes) = care.finding(&key).map(|f| f.changes.clone()) else {
            return;
        };
        let Some(screen) = care.screen_mut().filter(|s| !s.busy) else {
            return;
        };
        screen.busy = true;
        screen.message = None;
        let app = self.app_shell.clone();
        let session = app.session();
        cx.spawn_in(window, async move |this, cx| {
            if app.session() != session {
                return;
            }
            let outcome = app.edit_tracks(changes).await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.finish_care_write(
                    id,
                    &key,
                    outcome.map(|o| o.conflicts.is_empty()),
                    window,
                    cx,
                );
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// After a write from a finding's screen: done, or a message.
    fn finish_care_write(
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
            Ok(true) => {
                if let Some(finding) = care.finding(key) {
                    let filled: HashSet<_> = finding
                        .changes
                        .iter()
                        .filter(|change| {
                            change.field == TrackField::TrackNumber
                                && change.before.is_none()
                                && change.after.is_some()
                        })
                        .map(|change| change.track.clone())
                        .collect();
                    if !filled.is_empty()
                        && let Some(report) = &mut care.report
                    {
                        for finding in &mut report.findings {
                            if finding.kind == FindingKind::MissingTrackNumber {
                                finding.tracks.retain(|track| !filled.contains(track));
                                finding.reason = format!(
                                    "{} track(s) without track number",
                                    finding.tracks.len()
                                );
                            }
                        }
                        report.findings.retain(|finding| !finding.tracks.is_empty());
                    }
                }
                self.care_resolve(key, window, cx);
            }
            Ok(false) => {
                screen.message = Some(
                    "These tracks changed since the scan; nothing was written. Scan again."
                        .to_owned(),
                )
            }
            Err(error) => screen.message = Some(error.to_string()),
        }
    }

    /// Places the image, then gives it to the finding's tracks without a
    /// cover (or all, if asked).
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
        let targets: Vec<TrackDetails> = details
            .into_iter()
            .filter(|d| screen.replace_covers || d.track.cover_art.is_none())
            .collect();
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
                    this.finish_care_write(id, &key, outcome, window, cx);
                    cx.notify();
                });
            });
        })
        .detach();
        cx.notify();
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
