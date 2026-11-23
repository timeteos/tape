//! Library care: a local scan for missing info, suggested fixes, missing
//! covers and duplicates. Nothing is applied without a click; duplicates
//! are only compared (Keep both or Skip), never removed or merged.

use std::collections::HashSet;
use std::path::PathBuf;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    AnyWindowHandle, App, ClickEvent, Context, FocusHandle, ObjectFit, ScrollStrategy,
    UniformListScrollHandle, Window, div, img, px, rems,
};
use tape_app::{
    CareReport, CoverCandidate, Finding, FindingKind, TrackDetails, TrackField, TrackValue,
};

use crate::components::cover_search::{CoverSearch, OnUse, SearchOwner, render_cover_search};
use crate::components::metadata_editor::draft::{Change, display, field_edits, label};
use crate::components::metadata_editor::{ArtistRenameOrigin, EditorOrigin};
use crate::components::track_order::TrackOrderScreen;
use crate::components::ui::{
    OnClick, badge, card, checkbox, chip, dialog_footer, dialog_header, h_flex, icon, modal_layer,
    primary_button, secondary_button, v_flex, warning_note,
};
use crate::helpers::{format_bytes, format_seconds, tracks_text};
use crate::icons::Icon;
use crate::root::{Overlay, TapeRoot};
use crate::theme::theme;
use crate::{CareNext, CareOpen, CarePrevious, FocusNextField, FocusPreviousField, SaveEdit};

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

const KINDS: [(FindingKind, &str); 5] = [
    (FindingKind::MissingInfo, "Missing info"),
    (FindingKind::CheckInfo, "Check info"),
    (FindingKind::ArtistNames, "Artist names"),
    (FindingKind::MissingCover, "Missing covers"),
    (FindingKind::Duplicates, "Duplicates"),
];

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

fn finding_icon(kind: FindingKind) -> Icon {
    match kind {
        FindingKind::MissingInfo | FindingKind::MissingYear | FindingKind::MissingTrackNumber => {
            Icon::Warning
        }
        FindingKind::CheckInfo | FindingKind::ArtistNames => Icon::CircleAlert,
        FindingKind::MissingCover => Icon::FolderOpen,
        FindingKind::Duplicates => Icon::BookCopy,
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

    pub(crate) fn render_library_care(
        &self,
        care: &LibraryCare,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let body = match &care.screen {
            CareScreen::List => self.render_care_list(care, cx),
            CareScreen::Finding(screen) => match care.finding(&screen.key) {
                Some(finding) => self.render_care_finding(care, finding, screen, cx),
                None => div().into_any_element(),
            },
            CareScreen::TrackOrder(screen) => match care.finding(&screen.key) {
                Some(finding) => self.render_care_track_order(finding, screen, cx),
                None => div().into_any_element(),
            },
        };
        let is_track_order = matches!(care.screen, CareScreen::TrackOrder(_));
        let card = card(760.)
            .id("library-care")
            .h(px(560.))
            .key_context(if is_track_order {
                "TapeEditor"
            } else {
                "TapeCare"
            })
            .track_focus(&care.focus_handle)
            .when(is_track_order, |this| {
                this.on_action(cx.listener(|this, _: &SaveEdit, window, cx| {
                    cx.stop_propagation();
                    this.save_care_track_order(window, cx);
                }))
                .on_action(cx.listener(|_, _: &FocusNextField, window, cx| window.focus_next(cx)))
                .on_action(
                    cx.listener(|_, _: &FocusPreviousField, window, cx| window.focus_prev(cx)),
                )
            })
            .when(!is_track_order, |this| {
                this.on_action(cx.listener(Self::care_open_selected))
                    .on_action(cx.listener(|this, _: &CareNext, _, cx| this.care_move(true, cx)))
                    .on_action(
                        cx.listener(|this, _: &CarePrevious, _, cx| this.care_move(false, cx)),
                    )
            })
            .child(body);
        modal_layer(
            "library-care-backdrop",
            card,
            Some(Box::new(cx.listener(|this, _: &ClickEvent, window, cx| {
                let can_close = match this.care_mut().map(|care| &mut care.screen) {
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
                    this.close_overlay(window, cx);
                }
            }))),
        )
    }

    fn render_care_list(&self, care: &LibraryCare, cx: &mut Context<Self>) -> gpui::AnyElement {
        let t = theme();
        let scan_label = match (care.scanning, &care.report) {
            (true, _) => "Scanning…",
            (false, None) => "Scan library",
            (false, Some(_)) => "Scan again",
        };
        let scan = |cx: &mut Context<Self>| -> Option<OnClick> {
            (!care.scanning).then(|| -> OnClick {
                Box::new(cx.listener(|this, _: &ClickEvent, _, cx| this.scan_library(cx)))
            })
        };
        let status = care.report.as_ref().map(|report| {
            format!(
                "{} tracks scanned · {} to look at",
                report.scanned,
                care.count(None)
            )
        });

        let header = dialog_header(
            "Library care",
            Some(status.unwrap_or_else(|| "A little care for your collection".to_owned())),
            Some(Box::new(cx.listener(|this, _, window, cx| {
                this.close_overlay(window, cx)
            }))),
        );
        let review = (care.count(care.filter) > 0).then(|| {
            primary_button(
                "care-review",
                "Review findings",
                (!care.scanning).then(|| -> OnClick {
                    Box::new(cx.listener(|this, _: &ClickEvent, window, cx| {
                        this.care_open_selected(&CareOpen, window, cx);
                    }))
                }),
            )
        });

        let Some(_) = care.report.as_ref() else {
            return v_flex()
                .size_full()
                .gap_3()
                .child(header)
                .child(
                    v_flex()
                        .id("care-intro")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .items_center()
                        .gap_3()
                        .child(
                            div()
                                .text_color(t.text_secondary)
                                .child("Look for missing info, covers and duplicates."),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(t.text_muted)
                                .child("The scan reads your library on this device only."),
                        )
                        .children(
                            care.error
                                .clone()
                                .map(|error| div().text_color(t.text_error).child(error)),
                        ),
                )
                .child(dialog_footer(
                    None,
                    [primary_button("care-scan-first", scan_label, scan(cx))],
                ))
                .into_any_element();
        };

        let chips = div()
            .flex()
            .flex_wrap()
            .gap_2()
            .child(chip(
                "care-filter-all",
                format!("All {}", care.count(None)),
                care.filter.is_none(),
                Box::new(cx.listener(|this, _: &ClickEvent, _, cx| {
                    if let Some(care) = this.care_mut() {
                        care.filter = None;
                        care.selected = 0;
                        care.scroll.scroll_to_item(0, ScrollStrategy::Top);
                    }
                    cx.notify();
                })),
            ))
            .children(KINDS.iter().enumerate().map(|(index, &(kind, name))| {
                chip(
                    ("care-filter", index),
                    format!("{name} {}", care.count(Some(kind))),
                    care.filter == Some(kind),
                    Box::new(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        if let Some(care) = this.care_mut() {
                            care.filter = Some(kind);
                            care.selected = 0;
                            care.scroll.scroll_to_item(0, ScrollStrategy::Top);
                        }
                        cx.notify();
                    })),
                )
            }));

        let visible = care.visible();
        let list = if visible.is_empty() {
            h_flex()
                .flex_1()
                .justify_center()
                .text_color(t.text_muted)
                .child("Nothing to look at here.")
                .into_any_element()
        } else {
            let findings = Rc::new(
                visible
                    .into_iter()
                    .map(|finding| {
                        (
                            finding.key.clone(),
                            finding.kind,
                            finding.subject.clone(),
                            finding.reason.clone(),
                            finding.exact,
                        )
                    })
                    .collect::<Vec<_>>(),
            );
            let root = cx.entity().downgrade();
            crate::components::uniform_list::UniformList::new(
                "care-findings",
                findings.len(),
                px(56.),
                care.scroll.clone().into(),
                move |index, _, cx| {
                    let (key, kind, subject, reason, exact) = &findings[index];
                    root.update(cx, |this, cx| {
                        let key = key.clone();
                        let selected = this.care().is_some_and(|c| c.selected == index);
                        h_flex()
                            .id(("care-finding", index))
                            .h(px(56.))
                            .px(px(8.))
                            .py(px(6.))
                            .gap_2()
                            .rounded_sm()
                            .cursor_pointer()
                            .when(selected, |this| this.bg(t.bg_active))
                            .hover(|style| style.bg(theme().ghost_hover))
                            .child(icon(finding_icon(*kind), 14., t.icon))
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .child(div().truncate().child(subject.clone()))
                                    .child(
                                        div()
                                            .truncate()
                                            .text_xs()
                                            .text_color(t.text_muted)
                                            .child(reason.clone()),
                                    ),
                            )
                            .when(*kind == FindingKind::Duplicates && *exact, |this| {
                                this.child(badge("Same file", t.success))
                            })
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(t.text_secondary)
                                    .child("Review →"),
                            )
                            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                if let Some(care) = this.care_mut() {
                                    care.selected = index;
                                }
                                this.open_care_finding(key.clone(), window, cx);
                            }))
                            .into_any_element()
                    })
                    .unwrap_or_else(|_| div().into_any_element())
                },
            )
            .into_any_element()
        };

        v_flex()
            .size_full()
            .gap_3()
            .child(header)
            .child(chips.flex_none())
            .children(
                care.error.clone()
                    .map(|error| div().flex_none().line_clamp(2).text_color(t.text_error).child(error)),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .border_t_1()
                    .border_b_1()
                    .border_color(t.divider)
                    .py(px(4.))
                    .child(list),
            )
            .child(dialog_footer(
                Some(div().line_clamp(3).text_color(t.text_faint).child(
                    "Apply or keep a finding to clear it from this review. Skipped findings stay in the list.",
                ).into_any_element()),
                [secondary_button("care-scan", scan_label, scan(cx))].into_iter().chain(review),
            ))
            .into_any_element()
    }

    fn render_care_finding(
        &self,
        care: &LibraryCare,
        finding: &Finding,
        screen: &FindingScreen,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        // Findings without a suggestion open the editor, not this screen
        // (`open_care_finding`): the rest are suggested changes.
        let t = theme();
        let title = match finding.kind {
            FindingKind::MissingCover => "Find a cover",
            FindingKind::Duplicates => "Same recording, two tracks?",
            _ => "Review suggested changes",
        };
        let back: Option<OnClick> = (!screen.busy).then(|| -> OnClick {
            Box::new(cx.listener(|this, _: &ClickEvent, _, cx| {
                if let Some(care) = this.care_mut() {
                    care.screen = CareScreen::List;
                    care.covers = None;
                }
                cx.notify();
            }))
        });
        let header = div()
            .flex()
            .flex_none()
            .items_start()
            .gap_2()
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap(px(2.))
                    .child(
                        div()
                            .text_size(rems(15. / 16.))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .truncate()
                            .child(title),
                    )
                    .child(div().truncate().child(finding.subject.clone()))
                    .child(
                        div()
                            .text_xs()
                            .text_color(t.text_muted)
                            .truncate()
                            .child(finding.reason.clone()),
                    ),
            )
            .when(finding.kind == FindingKind::ArtistNames, |this| {
                let name = finding.subject.clone();
                let key = finding.key.clone();
                this.child(secondary_button(
                    "care-rename-artist",
                    "Rename artist…",
                    (!screen.busy).then(|| -> OnClick {
                        Box::new(cx.listener(move |this, _: &ClickEvent, window, cx| {
                            this.open_metadata_editor(
                                Vec::new(),
                                EditorOrigin::Artist {
                                    name: name.clone(),
                                    source: ArtistRenameOrigin::Care(key.clone()),
                                },
                                window,
                                cx,
                            );
                        }))
                    }),
                ))
            })
            .child(secondary_button("care-back", "Back", back));

        let content = match (&screen.details, finding.kind) {
            (_, _) if !finding.changes.is_empty() => suggestion_table(finding),
            (None, _) if screen.message.is_none() => div()
                .text_color(t.text_muted)
                .child("Reading the tracks…")
                .into_any_element(),
            (None, _) => div().into_any_element(),
            (Some(details), FindingKind::MissingCover) => {
                self.render_care_covers(care, details, screen, cx)
            }
            (Some(details), FindingKind::Duplicates) => duplicate_table(details),
            (Some(_), _) => div().into_any_element(),
        };

        let actions: Vec<gpui::AnyElement> = match finding.kind {
            FindingKind::MissingInfo
            | FindingKind::MissingYear
            | FindingKind::MissingTrackNumber
            | FindingKind::CheckInfo
            | FindingKind::ArtistNames => {
                let key = finding.key.clone();
                vec![
                    secondary_button(
                        "care-keep-current",
                        "Keep current",
                        (!screen.busy).then(|| -> OnClick {
                            Box::new(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                this.care_resolve(&key, window, cx);
                            }))
                        }),
                    ),
                    secondary_button(
                        "care-skip",
                        "Skip",
                        (!screen.busy).then(|| -> OnClick {
                            Box::new(cx.listener(|this, _: &ClickEvent, window, cx| {
                                this.care_skip(window, cx)
                            }))
                        }),
                    ),
                    primary_button(
                        "care-apply",
                        if screen.busy { "Applying…" } else { "Apply" },
                        (!screen.busy).then(|| -> OnClick {
                            Box::new(cx.listener(|this, _: &ClickEvent, window, cx| {
                                this.apply_suggestion(window, cx)
                            }))
                        }),
                    ),
                ]
            }
            FindingKind::Duplicates => {
                let key = finding.key.clone();
                vec![
                    secondary_button(
                        "care-skip",
                        "Skip",
                        Some(Box::new(cx.listener(|this, _: &ClickEvent, window, cx| {
                            this.care_skip(window, cx)
                        }))),
                    ),
                    primary_button(
                        "care-keep-both",
                        "Keep both",
                        Some(Box::new(cx.listener(
                            move |this, _: &ClickEvent, window, cx| {
                                this.care_resolve(&key, window, cx);
                            },
                        ))),
                    ),
                ]
            }
            FindingKind::MissingCover => {
                let has_cover = screen
                    .details
                    .iter()
                    .flatten()
                    .any(|d| d.track.cover_art.is_some());
                let replace = screen.replace_covers;
                let mut actions = Vec::new();
                if has_cover {
                    actions.push(
                        h_flex()
                            .id("care-replace-covers")
                            .gap_1()
                            .cursor_pointer()
                            .text_xs()
                            .text_color(t.text_secondary)
                            .child(checkbox(replace))
                            .child("Replace existing covers too")
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                if let Some(screen) = this.care_mut().and_then(|c| c.screen_mut()) {
                                    screen.replace_covers = !screen.replace_covers;
                                }
                                cx.notify();
                            }))
                            .into_any_element(),
                    );
                }
                actions.push(secondary_button(
                    "care-choose-cover",
                    "Choose local image…",
                    (!screen.busy && screen.details.is_some()).then(|| -> OnClick {
                        Box::new(cx.listener(|this, _: &ClickEvent, window, cx| {
                            this.choose_care_cover(window, cx)
                        }))
                    }),
                ));
                actions.push(secondary_button(
                    "care-skip",
                    "Skip album",
                    (!screen.busy).then(|| -> OnClick {
                        Box::new(cx.listener(|this, _: &ClickEvent, window, cx| {
                            this.care_skip(window, cx)
                        }))
                    }),
                ));
                actions
            }
        };

        let note = match finding.kind {
            FindingKind::MissingCover => None,
            FindingKind::Duplicates => Some(
                "Tape does not remove or merge tracks here: both stay in your library. \
                 To free space, remove a file from this device from the track's menu.",
            ),
            _ => Some("A rule on this device suggested this; nothing was looked up online."),
        };

        v_flex()
            .size_full()
            .gap_3()
            .child(header)
            .child(
                div()
                    .id("care-finding-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(
                        v_flex()
                            .gap_2()
                            .child(content)
                            .children(screen.message.clone().map(warning_note)),
                    ),
            )
            .child(
                dialog_footer(
                    note.map(|note| {
                        div()
                            .line_clamp(3)
                            .text_color(t.text_faint)
                            .child(note)
                            .into_any_element()
                    }),
                    actions,
                )
                .pt(px(12.))
                .border_t_1()
                .border_color(t.divider),
            )
            .into_any_element()
    }

    fn render_care_covers(
        &self,
        care: &LibraryCare,
        details: &[TrackDetails],
        screen: &FindingScreen,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let t = theme();
        let summary = div().text_xs().text_color(t.text_muted).child(format!(
            "{} without a cover",
            tracks_text(
                details
                    .iter()
                    .filter(|d| d.track.cover_art.is_none())
                    .count()
            )
        ));
        let search = match (&care.covers, self.status_view.can_import) {
            _ if screen.busy => div()
                .text_color(t.text_muted)
                .child("Saving the cover…")
                .into_any_element(),
            (Some(search), true) => {
                let on_search: OnClick = Box::new(cx.listener(|this, _: &ClickEvent, _, cx| {
                    this.search_covers(SearchOwner::Care, cx);
                }));
                let on_use: OnUse = {
                    let this = cx.entity().downgrade();
                    Rc::new(move |index, _: &CoverCandidate, window, cx: &mut App| {
                        let window = window.window_handle();
                        let _ = this.update(cx, |this, cx| {
                            this.download_search_cover(
                                SearchOwner::Care,
                                index,
                                move |this, path, cx| {
                                    this.apply_care_cover(path, window, cx);
                                },
                                cx,
                            );
                        });
                    })
                };
                render_cover_search(search, on_search, on_use)
            }
            (None, true) => div()
                .text_xs()
                .text_color(t.text_muted)
                .child("These tracks have no album name to search for; choose a local image.")
                .into_any_element(),
            (_, false) => div().into_any_element(),
        };
        v_flex()
            .gap_3()
            .child(summary)
            .child(search)
            .into_any_element()
    }
}

fn shown(value: Option<&TrackValue>) -> String {
    match value {
        None => "—".to_owned(),
        Some(TrackValue::Cover { .. }) => "Cover".to_owned(),
        Some(value) => display(value),
    }
}

/// Field | Current | Suggested. Group identical sort-name edits by field.
fn suggestion_table(finding: &Finding) -> gpui::AnyElement {
    let t = theme();
    let cell = |text: String, color| div().flex_1().min_w_0().text_color(color).child(text);
    let header = div()
        .flex()
        .gap_2()
        .pb(px(4.))
        .text_xs()
        .child(cell("Field".to_owned(), t.text_muted))
        .child(cell("Current".to_owned(), t.text_muted))
        .child(cell("Suggested".to_owned(), t.text_muted));
    let mut rows = Vec::new();
    for change in finding
        .changes
        .iter()
        .filter(|change| change.before != change.after)
    {
        let field = label(change.field);
        let before = shown(change.before.as_ref());
        let after = shown(change.after.as_ref());
        if finding.kind == FindingKind::ArtistNames
            && let Some((_, _, _, count)) = rows
                .iter_mut()
                .find(|(f, b, a, _)| *f == field && *b == before && *a == after)
        {
            *count += 1;
        } else {
            rows.push((field, before, after, 1));
        }
    }
    v_flex()
        .child(header)
        .children(rows.into_iter().map(|(field, before, after, count)| {
            let field = if count > 1 {
                format!("{field} · {}", tracks_text(count))
            } else {
                field.into()
            };
            div()
                .flex()
                .gap_2()
                .py(px(4.))
                .border_t_1()
                .border_color(t.divider)
                .child(cell(field, t.text_secondary))
                .child(cell(before, t.text_muted))
                .child(cell(after, t.text_primary))
        }))
        .into_any_element()
}

/// The group's tracks side by side (up to three), every field shown.
fn duplicate_table(details: &[TrackDetails]) -> gpui::AnyElement {
    let t = theme();
    let shown_tracks = &details[..details.len().min(3)];
    let row = |name: &str, values: Vec<gpui::AnyElement>| {
        div()
            .flex()
            .gap_2()
            .py(px(4.))
            .border_t_1()
            .border_color(t.divider)
            .child(
                div()
                    .w(px(110.))
                    .flex_none()
                    .text_xs()
                    .text_color(t.text_muted)
                    .child(name.to_owned()),
            )
            .children(
                values
                    .into_iter()
                    .map(|value| div().flex_1().min_w_0().child(value)),
            )
    };
    let text_row = |field: TrackField| {
        let values: Vec<String> = shown_tracks
            .iter()
            .map(|d| shown(d.track.field(field).as_ref()))
            .collect();
        let differs = values.iter().any(|v| *v != values[0]);
        row(
            label(field),
            values
                .into_iter()
                .map(|value| {
                    div()
                        .truncate()
                        .text_color(if differs { t.warning } else { t.text_primary })
                        .child(value)
                        .into_any_element()
                })
                .collect(),
        )
    };
    let plain_row = |name: &str, value: &dyn Fn(&TrackDetails) -> String| {
        row(
            name,
            shown_tracks
                .iter()
                .map(|d| div().truncate().child(value(d)).into_any_element())
                .collect(),
        )
    };
    let covers = row(
        "Cover",
        shown_tracks
            .iter()
            .map(|d| {
                let thumb = div()
                    .size(px(48.))
                    .rounded_sm()
                    .overflow_hidden()
                    .bg(t.artwork_fallback_bg);
                match &d.artwork_path {
                    Some(path) => thumb
                        .child(img(path.clone()).size_full().object_fit(ObjectFit::Cover))
                        .into_any_element(),
                    None => thumb.into_any_element(),
                }
            })
            .collect(),
    );
    v_flex()
        .child(row(
            "",
            (0..shown_tracks.len())
                .map(|index| {
                    div()
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .child(format!("Track {}", (b'A' + index as u8) as char))
                        .into_any_element()
                })
                .collect(),
        ))
        .child(text_row(TrackField::Title))
        .child(text_row(TrackField::Artist))
        .child(text_row(TrackField::Album))
        .child(text_row(TrackField::AlbumArtist))
        .child(text_row(TrackField::TrackNumber))
        .child(text_row(TrackField::DiscNumber))
        .child(text_row(TrackField::Year))
        .child(covers)
        .child(plain_row("Duration", &|d| {
            d.track
                .duration_seconds
                .map_or_else(|| "—".to_owned(), |s| format_seconds(u64::from(s)))
        }))
        .child(plain_row("Size", &|d| format_bytes(d.track.size_bytes)))
        .child(plain_row("Listens", &|d| d.track.listen_count.to_string()))
        .child(plain_row("File", &|d| {
            if d.local {
                "On this device".to_owned()
            } else {
                "Not on this device".to_owned()
            }
        }))
        .when(details.len() > 3, |this| {
            this.child(
                div()
                    .pt(px(4.))
                    .text_xs()
                    .text_color(t.text_muted)
                    .child(format!("and {} more", details.len() - 3)),
            )
        })
        .into_any_element()
}
