//! Library care: the list of finding cards, and the cover screen. Duplicate
//! comparison is in `compare.rs`.

use std::collections::HashSet;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{App, ClickEvent, Context, Hsla, div, list, px, rems};
use tape_app::{Finding, FindingKind, Fix, TrackDetails, TrackEdit, TrackField, TrackValue};

use super::compare::shown;
use super::{CareScreen, Filter, FindingScreen, LibraryCare, cover_targets, fix_edits};
use crate::components::cover_search::{CoverScreen, CoverSearch, OnBack, SearchOwner};
use crate::components::metadata_editor::draft::label;
use crate::components::selectable_text::selectable_text;
use crate::components::ui::{
    OnClick, badge, card, chip, dialog_header, ghost_icon_button, h_flex, icon, link_button,
    modal_layer, mono, muted_text, primary_button, secondary_button, subscreen_header, v_flex,
    warning_note,
};
use crate::helpers::tracks_text;
use crate::icons::Icon;
use crate::root::TapeRoot;
use crate::theme::theme;
use crate::{FocusNextField, FocusPreviousField, SaveEdit};

/// Preview rows a card shows before "Show all".
const PREVIEW_ROWS: usize = 6;

/// The width of a card's field label; the note under the field lines up with
/// the field.
const LABEL_WIDTH: f32 = 84.;

fn finding_icon(kind: FindingKind) -> Icon {
    match kind {
        FindingKind::MissingInfo | FindingKind::MissingYear | FindingKind::MissingTrackNumber => {
            Icon::Warning
        }
        FindingKind::TitleFields
        | FindingKind::TitleNoise
        | FindingKind::TitleGuests
        | FindingKind::SplitArtists
        | FindingKind::SimilarNames
        | FindingKind::ArtistSort
        | FindingKind::SplitAlbum => Icon::CircleAlert,
        FindingKind::MissingCover | FindingKind::LowResCover => Icon::FolderOpen,
        FindingKind::Duplicates => Icon::RecordStack,
    }
}

/// The distinct (field, before, after) of a fix in first-appearance order,
/// with the number of tracks each covers and the first change's values (the
/// artist chips read their names). Writes that change nothing are left out.
fn preview_rows(fix: &Fix) -> Vec<PreviewRow<'_>> {
    let mut rows: Vec<PreviewRow> = Vec::new();
    for change in fix.changes.iter().filter(|c| c.before != c.after) {
        let before = shown(&change.before);
        let after = shown(&change.after);
        match rows
            .iter_mut()
            .find(|(f, b, a, ..)| *f == change.field && *b == before && *a == after)
        {
            Some(row) => row.3 += 1,
            None => rows.push((
                change.field,
                before,
                after,
                1,
                (&change.before, &change.after),
            )),
        }
    }
    rows
}

/// (field, before, after, tracks, (before, after) values) of `preview_rows`.
type PreviewRow<'a> = (
    TrackField,
    String,
    String,
    usize,
    (&'a TrackValue, &'a TrackValue),
);

/// The height of a preview line, in rems: a chip's, so that text lines and chip
/// lines share one baseline.
const PREVIEW_LINE: f32 = 1.375;

/// A tag's left padding. Plain values are inset as much, so that every
/// value's text starts in one column.
const VALUE_INSET: f32 = 6.;

/// A card's padding, and the size of its icon.
const CARD_PADDING: f32 = 10.;
const ICON_SIZE: f32 = 14.;

/// An artist list as a wrapping row of flat tags. Names missing from `other`
/// (the list on the other side) stand out: struck through before, accent
/// after.
fn artist_chips(names: &[&str], other: &[&str], after: bool) -> gpui::AnyElement {
    let t = theme();
    if names.is_empty() {
        return div()
            .pl(px(VALUE_INSET))
            .text_color(t.text_muted)
            .child("—")
            .into_any_element();
    }
    h_flex()
        .flex_wrap()
        .gap(px(4.))
        .children(names.iter().map(|name| {
            let changed = !other.contains(name);
            let added = changed && after;
            div()
                .h(rems(PREVIEW_LINE))
                .flex()
                .items_center()
                .px(px(VALUE_INSET))
                .rounded_sm()
                .when(!changed, |this| this.bg(t.bg_muted))
                .when(added, |this| this.bg(Hsla::from(t.accent).opacity(0.22)))
                .text_color(if added { t.text_primary } else { t.text_muted })
                .when(changed && !after, |this| this.line_through())
                .child(name.to_string())
        }))
        .into_any_element()
}

/// The card's button: the fix's action, completed for a typed value with the
/// tracks it changes (`edits` from `fix_edits`; all its tracks while the value
/// is empty or invalid).
fn action_label(fix: &Fix, edits: Option<&[TrackEdit]>) -> String {
    let Some(input) = &fix.input else {
        return fix.action.clone();
    };
    let typed = edits.map_or(input.edits.as_slice(), |edits| &edits[fix.changes.len()..]);
    let tracks: HashSet<_> = typed.iter().map(|edit| &edit.track).collect();
    format!("{} for {}", fix.action, tracks_text(tracks.len()))
}

impl TapeRoot {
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
        let card = card(1000.)
            .id("library-care")
            .h(px(680.))
            .track_focus(&care.focus_handle)
            .when(is_track_order, |this| {
                this.key_context("TapeEditor")
                    .on_action(cx.listener(|this, _: &SaveEdit, window, cx| {
                        cx.stop_propagation();
                        this.save_care_track_order(window, cx);
                    }))
                    .on_action(
                        cx.listener(|_, _: &FocusNextField, window, cx| window.focus_next(cx)),
                    )
                    .on_action(
                        cx.listener(|_, _: &FocusPreviousField, window, cx| window.focus_prev(cx)),
                    )
            })
            .child(body);
        modal_layer(
            "library-care-backdrop",
            card,
            Some(Box::new(cx.listener(|this, _: &ClickEvent, window, cx| {
                this.care_close(window, cx)
            }))),
        )
    }

    fn render_care_list(&self, care: &LibraryCare, cx: &mut Context<Self>) -> gpui::AnyElement {
        let t = theme();
        let scan_label = if care.scanning {
            "Scanning…"
        } else {
            "Scan again"
        };
        let scan = |cx: &mut Context<Self>| -> Option<OnClick> {
            (!care.scanning).then(|| -> OnClick {
                Box::new(cx.listener(|this, _: &ClickEvent, _, cx| this.scan_library(cx)))
            })
        };
        let close = cx.listener(|this, _: &ClickEvent, window, cx| this.close_overlay(window, cx));

        // The scan starts as Library care opens; a failed one can be retried.
        let Some(report) = care.report.as_ref() else {
            return v_flex()
                .size_full()
                .gap_3()
                .child(dialog_header(
                    "Library care",
                    Some("A little care for your collection"),
                    Some(Box::new(close)),
                ))
                .child(
                    v_flex()
                        .id("care-scanning")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .items_center()
                        .justify_center()
                        .gap_3()
                        .child(
                            div().text_color(t.text_secondary).child(match &care.error {
                                None => "Scanning your library on this device…".into_any_element(),
                                Some(error) => div()
                                    .text_color(t.text_error)
                                    .child(selectable_text("care-scan-error", error.clone()))
                                    .into_any_element(),
                            }),
                        )
                        .children(
                            care.error
                                .is_some()
                                .then(|| primary_button("care-scan-retry", "Try again", scan(cx))),
                        ),
                )
                .into_any_element();
        };

        let header = h_flex()
            .flex_none()
            .gap_2()
            .child(
                dialog_header(
                    "Library care",
                    Some(format!(
                        "{} tracks scanned · {} to look at",
                        report.scanned,
                        care.count(Filter::All)
                    )),
                    None,
                )
                .flex_1()
                .min_w_0(),
            )
            .child(secondary_button(
                "care-fill-artist-photos",
                "Fill artist photos…",
                Some(Box::new(cx.listener(|this, _: &ClickEvent, window, cx| {
                    this.open_artist_image_fill(true, window, cx);
                }))),
            ))
            .child(secondary_button("care-scan", scan_label, scan(cx)))
            .child(ghost_icon_button("care-close", Icon::Close, close));

        let filters = v_flex().w(px(170.)).flex_none().gap_1().children(
            Filter::ALL.into_iter().enumerate().map(|(index, filter)| {
                h_flex()
                    .id(("care-filter", index))
                    .h(px(28.))
                    .px(px(8.))
                    .gap_2()
                    .justify_between()
                    .rounded_sm()
                    .cursor_pointer()
                    .text_xs()
                    .when(care.filter == filter, |this| this.bg(t.bg_active))
                    .hover(|style| style.bg(theme().ghost_hover))
                    .child(filter.name())
                    .child(
                        div()
                            .text_color(t.text_muted)
                            .child(care.count(filter).to_string()),
                    )
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.set_care_filter(filter, cx)
                    }))
            }),
        );

        let rows = if care.shown.is_empty() {
            h_flex()
                .size_full()
                .justify_center()
                .text_color(t.text_muted)
                .child(selectable_text(
                    "care-no-findings",
                    "Nothing to look at here.",
                ))
                .into_any_element()
        } else {
            let root = cx.entity().downgrade();
            list(care.list.clone(), move |row, _window, cx| {
                root.update(cx, |this, cx| {
                    this.ensure_care_input(row, cx);
                    match this.care() {
                        Some(care) => this.render_care_card(care, row, cx),
                        None => div().into_any_element(),
                    }
                })
                .unwrap_or_else(|_| div().into_any_element())
            })
            .size_full()
            .into_any_element()
        };

        v_flex()
            .size_full()
            .gap_3()
            .child(header)
            .children(care.error.clone().map(|error| {
                div()
                    .flex_none()
                    .line_clamp(2)
                    .text_color(t.text_error)
                    .child(selectable_text("care-scan-error", error))
            }))
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .items_start()
                    .gap_3()
                    .border_t_1()
                    .border_color(t.divider)
                    .pt(px(12.))
                    .child(filters)
                    .child(div().flex_1().min_w_0().h_full().child(rows)),
            )
            .into_any_element()
    }

    /// One finding: what is wrong, the fix to pick and preview, the actions.
    fn render_care_card(
        &self,
        care: &LibraryCare,
        row: usize,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let t = theme();
        let Some((index, finding)) = care
            .shown
            .get(row)
            .and_then(|&index| Some((index, care.report.as_ref()?.findings.get(index)?)))
        else {
            return div().into_any_element();
        };
        let card = care.cards.get(&finding.key);
        let busy = card.is_some_and(|card| card.busy);
        let expanded = card.is_some_and(|card| card.expanded);
        let key = &finding.key;
        let fix = finding.fix.as_ref();
        let spec = fix.and_then(|fix| fix.input.as_ref());
        let entity = card.and_then(|card| card.input.clone());
        let text = entity
            .as_ref()
            .map(|entity| entity.read(cx).text().to_owned())
            .unwrap_or_default();
        let parsed = fix.map(|fix| fix_edits(fix, &text));
        let ready = !busy && !care.scanning && matches!(parsed, Some(Ok(_)));
        let action =
            fix.map(|fix| action_label(fix, parsed.as_ref().and_then(|p| p.as_deref().ok())));
        // An empty field only disables the button.
        let invalid = parsed
            .and_then(Result::err)
            .filter(|error| !error.is_empty());

        let preview = fix.map(preview_rows).unwrap_or_default();
        let total = preview.len();
        let visible = if expanded {
            total
        } else {
            total.min(PREVIEW_ROWS)
        };
        // The same gap as between wrapped chip lines.
        let preview_rows = v_flex()
            .gap(px(4.))
            .children(preview.into_iter().take(visible).map(
                |(field, before, after, count, values)| {
                    let chips = match values {
                        (TrackValue::Artists(before), TrackValue::Artists(after)) => {
                            let before: Vec<&str> = before.names().collect();
                            let after: Vec<&str> = after.names().collect();
                            Some((
                                artist_chips(&before, &after, false),
                                artist_chips(&after, &before, true),
                            ))
                        }
                        _ => None,
                    };
                    let side = || div().flex_1().min_w_0();
                    let (before_side, after_side) = match chips {
                        Some((before, after)) => (side().child(before), side().child(after)),
                        None => (
                            side()
                                .pl(px(VALUE_INSET))
                                .truncate()
                                .text_color(t.text_muted)
                                .when(before != "—", |this| this.line_through())
                                .child(before),
                            side()
                                .pl(px(VALUE_INSET))
                                .truncate()
                                .text_color(t.text_primary)
                                .child(after),
                        ),
                    };
                    h_flex()
                        .items_start()
                        .gap_2()
                        .text_xs()
                        .line_height(rems(PREVIEW_LINE))
                        .child(
                            div()
                                .w(px(84.))
                                .flex_none()
                                .text_color(t.text_muted)
                                .child(label(field)),
                        )
                        .child(before_side)
                        .child(div().flex_none().text_color(t.text_faint).child("→"))
                        .child(after_side)
                        .when(count > 1, |this| {
                            this.child(
                                div()
                                    .flex_none()
                                    .text_color(t.text_muted)
                                    .child(format!("· {}", tracks_text(count))),
                            )
                        })
                },
            ))
            .when(total > PREVIEW_ROWS, |this| {
                let key = key.clone();
                this.child(link_button(
                    ("care-expand", index),
                    if expanded {
                        "Show less".to_owned()
                    } else {
                        format!("Show all {total}")
                    },
                    Some(Box::new(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        if let Some(care) = this.care_mut() {
                            let card = care.cards.entry(key.clone()).or_default();
                            card.expanded = !card.expanded;
                            // The card's height changes.
                            care.list.remeasure();
                        }
                        cx.notify();
                    }))),
                ))
            });

        // What a finding without a fix is corrected with, or a fix is helped by.
        let by_hand = match finding.kind {
            FindingKind::MissingYear => Some("Look up year…"),
            FindingKind::MissingTrackNumber => Some("Order tracks…"),
            FindingKind::MissingCover | FindingKind::LowResCover => Some("Find cover…"),
            FindingKind::Duplicates => Some("Compare…"),
            _ => None,
        };
        let by_hand_click = |cx: &mut Context<Self>| -> Option<OnClick> {
            let key = key.clone();
            (!busy).then(|| -> OnClick {
                Box::new(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    this.open_care_finding(key.clone(), window, cx)
                }))
            })
        };
        let dismiss = {
            let key = key.clone();
            link_button(
                ("care-dismiss", index),
                "Not a problem",
                (!busy).then(|| -> OnClick {
                    Box::new(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        if let Some(care) = this.care_mut() {
                            care.dismiss([key.clone()]);
                        }
                        cx.notify();
                    }))
                }),
            )
        };
        // One primary button: the fix, or opening what corrects the finding.
        let primary = match (action, by_hand) {
            (Some(action), _) => {
                let key = key.clone();
                Some(primary_button(
                    ("care-apply", index),
                    if busy {
                        "Applying…".to_owned()
                    } else {
                        action
                    },
                    ready.then(|| -> OnClick {
                        Box::new(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.apply_care_fix(key.clone(), cx)
                        }))
                    }),
                ))
            }
            (None, Some(label)) => Some(primary_button(
                ("care-by-hand", index),
                label,
                by_hand_click(cx),
            )),
            (None, None) => None,
        };
        let look_up = fix
            .zip(by_hand)
            .map(|(_, label)| secondary_button(("care-by-hand", index), label, by_hand_click(cx)));

        let field = spec.zip(entity.clone());
        let actions = h_flex()
            .gap_2()
            .items_center()
            .when_some(field.clone(), |this, (spec, entity)| {
                this.child(
                    mono(div())
                        .w(px(LABEL_WIDTH))
                        .flex_none()
                        .text_xs()
                        .text_color(t.text_muted)
                        .child(spec.label.clone()),
                )
                .child(div().flex_1().min_w_0().child(entity))
            })
            .when(field.is_none(), |this| this.child(div().flex_1()))
            .child(
                h_flex()
                    .flex_none()
                    .gap_2()
                    .items_center()
                    .children(look_up)
                    .child(dismiss)
                    .children(primary),
            );

        // Under the field: why the button is off, or what to know and the
        // other values to fill it with.
        let suggestions = spec
            .filter(|_| entity.is_some())
            .map(|spec| spec.suggestions.as_slice())
            .filter(|suggestions| !suggestions.is_empty());
        let hint = spec.and_then(|spec| spec.hint.clone());
        let note = (invalid.is_some() || hint.is_some() || suggestions.is_some()).then(|| {
            v_flex()
                .pl(px(LABEL_WIDTH + 8.))
                .text_xs()
                .text_color(t.text_muted)
                .children(invalid.map(|error| div().text_color(t.text_error).child(error)))
                .when(invalid.is_none(), |this| {
                    this.children(hint.map(|hint| div().child(hint))).when_some(
                        suggestions,
                        |this, suggestions| {
                            // The choices; the field takes the one clicked.
                            this.child(h_flex().flex_wrap().gap_1().children(
                                suggestions.iter().enumerate().map(|(n, (name, count))| {
                                    let (name, input) = (name.clone(), entity.clone());
                                    chip(
                                        format!("care-choice-{index}-{n}"),
                                        format!("{name} · {}", tracks_text(*count)),
                                        text == name,
                                        Box::new(cx.listener(move |_, _: &ClickEvent, _, cx| {
                                            if let Some(input) = &input {
                                                input.update(cx, |input, cx| {
                                                    input.set_text(name.clone(), cx)
                                                });
                                            }
                                            cx.notify();
                                        })),
                                    )
                                }),
                            ))
                        },
                    )
                })
        });
        // Their count shows in the reason where it is not already.
        let reason = match finding.kind {
            FindingKind::SimilarNames | FindingKind::ArtistSort => {
                format!("{} · {}", finding.reason, tracks_text(finding.tracks.len()))
            }
            _ => finding.reason.clone(),
        };

        // The body lines up with the subject, past the icon.
        let body_inset = CARD_PADDING + ICON_SIZE + 12.;
        div()
            .id(("care-card", index))
            .w_full()
            .pb(px(8.))
            .when(field.is_some(), |this| {
                // Enter applies the fix.
                let key = key.clone();
                this.key_context("TapeEditor").on_action(cx.listener(
                    move |this, _: &SaveEdit, _, cx| {
                        cx.stop_propagation();
                        this.apply_care_fix(key.clone(), cx)
                    },
                ))
            })
            .child(
                v_flex()
                    .rounded_sm()
                    .border_1()
                    .border_color(t.border)
                    .child(
                        h_flex()
                            .items_start()
                            .gap_3()
                            .p(px(CARD_PADDING))
                            .child(div().pt(px(2.)).child(icon(
                                finding_icon(finding.kind),
                                ICON_SIZE,
                                t.icon,
                            )))
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .child(
                                        h_flex()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                                    .child(selectable_text(
                                                        ("care-subject", index),
                                                        finding.subject.clone(),
                                                    )),
                                            )
                                            .when(
                                                finding.kind == FindingKind::Duplicates
                                                    && finding.exact,
                                                |this| this.child(badge("Same file", t.success)),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(t.text_muted)
                                            .child(selectable_text(("care-reason", index), reason)),
                                    ),
                            ),
                    )
                    .when(total > 0, |this| {
                        this.child(
                            div()
                                .px(px(CARD_PADDING))
                                .pb(px(CARD_PADDING))
                                .pl(px(body_inset))
                                .child(preview_rows),
                        )
                    })
                    .child(
                        v_flex()
                            .gap_2()
                            .border_t_1()
                            .border_color(t.divider)
                            .p(px(CARD_PADDING))
                            .pl(px(body_inset))
                            .child(actions)
                            .children(note)
                            .children(card.and_then(|card| card.message.clone()).map(|message| {
                                div().text_xs().text_color(t.text_error).child(message)
                            })),
                    ),
            )
            .into_any_element()
    }

    fn render_care_finding(
        &self,
        care: &LibraryCare,
        finding: &Finding,
        screen: &FindingScreen,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        // Only covers and duplicate comparison have a screen
        // (`open_care_finding`).
        match (finding.kind, &screen.details, &care.covers) {
            (FindingKind::Duplicates, Some(details), _) => {
                self.render_care_compare(finding, details, screen, cx)
            }
            (FindingKind::Duplicates, None, _) | (_, _, None) => {
                self.render_care_loading(finding, screen, cx)
            }
            (_, details, Some(search)) => {
                self.render_care_cover(finding.kind, details.as_deref(), search, screen, cx)
            }
        }
    }

    /// "← Library care / {title}" of a care screen: back goes to the list
    /// (or the screen before), ✕ closes Library care.
    pub(super) fn care_subscreen_header(
        &self,
        title: &str,
        can_go_back: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        subscreen_header(
            "Library care",
            can_go_back.then(|| -> OnClick {
                Box::new(cx.listener(|this, _: &ClickEvent, window, cx| this.care_back(window, cx)))
            }),
            title,
            Box::new(cx.listener(|this, _: &ClickEvent, window, cx| this.care_close(window, cx))),
        )
    }

    /// The tracks are being read, or could not be.
    fn render_care_loading(
        &self,
        finding: &Finding,
        screen: &FindingScreen,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let title = if finding.kind == FindingKind::Duplicates {
            "Compare"
        } else {
            "Cover"
        };
        v_flex()
            .flex_1()
            .min_h_0()
            .gap_3()
            .child(self.care_subscreen_header(title, !screen.busy, cx))
            .child(match &screen.message {
                Some(message) => warning_note(message.clone()),
                None => muted_text("care-reading-tracks", "Reading the tracks…").into_any_element(),
            })
            .into_any_element()
    }

    /// The cover screen of a missing or low-resolution cover.
    fn render_care_cover(
        &self,
        kind: FindingKind,
        details: Option<&[TrackDetails]>,
        search: &CoverSearch,
        screen: &FindingScreen,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let missing = kind == FindingKind::MissingCover;
        let busy = screen.busy;
        let targets = details.map_or(0, |details| cover_targets(kind, details).len());
        let this = cx.entity().downgrade();
        let back: OnBack = Rc::new(move |_, window, cx: &mut App| {
            let _ = this.update(cx, |this, cx| this.care_back(window, cx));
        });
        self.render_cover_screen(
            search,
            CoverScreen {
                owner: SearchOwner::Care,
                back_label: "Library care".to_owned(),
                back: (!busy).then_some(back),
                close: Box::new(
                    cx.listener(|this, _: &ClickEvent, window, cx| this.care_close(window, cx)),
                ),
                title: "Cover".to_owned(),
                choose: (!busy && details.is_some()).then(|| -> OnClick {
                    Box::new(cx.listener(|this, _: &ClickEvent, window, cx| {
                        this.choose_care_cover(window, cx)
                    }))
                }),
                summary: format!(
                    "{} the cover of {}.",
                    if missing { "Sets" } else { "Replaces" },
                    tracks_text(targets)
                ),
                use_label: match (busy, missing) {
                    (true, _) => "Saving…",
                    (_, true) => "Set cover",
                    (_, false) => "Replace cover",
                }
                .to_owned(),
                on_use: (!busy && details.is_some()).then(|| -> OnClick {
                    Box::new(cx.listener(|this, _: &ClickEvent, window, cx| {
                        let window = window.window_handle();
                        this.download_selected_cover(
                            SearchOwner::Care,
                            move |this, path, _, cx| this.apply_care_cover(path, window, cx),
                            cx,
                        );
                    }))
                }),
                notice: screen.message.clone(),
            },
            cx,
        )
    }
}
