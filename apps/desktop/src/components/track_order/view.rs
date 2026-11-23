//! Track-order review with selectable metadata and feedback.

use std::collections::HashSet;

use gpui::prelude::*;
use gpui::{ClickEvent, Context, div, px, rems};
use tape_app::{Finding, TrackDetails, TrackOrderResolution};

use super::draft::TrackOrderEvaluation;
use super::{LookupState, TrackOrderPhase, TrackOrderScreen};
use crate::components::progress_ring::spinner;
use crate::components::selectable_text::selectable_text;
use crate::components::ui::{
    OnClick, badge, dialog_footer, h_flex, link_button, mono, primary_button, secondary_button,
    v_flex, warning_note,
};
use crate::helpers::{format_seconds, tracks_text};
use crate::root::TapeRoot;
use crate::theme::theme;

impl TapeRoot {
    pub(crate) fn render_care_track_order(
        &self,
        finding: &Finding,
        screen: &TrackOrderScreen,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let t = theme();
        let evaluation = screen.evaluate(cx);
        let has_changes = !evaluation.edits.is_empty();
        let can_save = matches!(
            screen.phase,
            TrackOrderPhase::Editing | TrackOrderPhase::Failed(_)
        ) && evaluation.valid
            && has_changes;

        let subtitle = screen
            .loaded
            .as_deref()
            .and_then(|loaded| {
                let first = loaded.first()?;
                let artist = first
                    .track
                    .album_artist
                    .as_deref()
                    .unwrap_or(&first.track.artist);
                Some(match &first.track.album {
                    Some(album) => format!("{album} · {artist} · {}", tracks_text(loaded.len())),
                    None => format!("{artist} · {}", tracks_text(loaded.len())),
                })
            })
            .unwrap_or_else(|| finding.subject.clone());

        let back: Option<OnClick> = (!screen.is_saving()).then(|| -> OnClick {
            Box::new(cx.listener(|this, _: &ClickEvent, window, cx| {
                this.care_back(window, cx);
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
                            .child(selectable_text("order-title", "Set track numbers")),
                    )
                    .child(
                        div()
                            .truncate()
                            .child(selectable_text("order-subtitle", subtitle)),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(t.text_muted)
                            .truncate()
                            .child(selectable_text("order-reason", finding.reason.clone())),
                    ),
            )
            .child(secondary_button("care-back", "Back", back));

        let body: gpui::AnyElement = match (&screen.phase, &screen.loaded) {
            (TrackOrderPhase::Loading, _) => div()
                .text_color(t.text_muted)
                .child(selectable_text("order-reading", "Reading the tracks…"))
                .into_any_element(),
            (TrackOrderPhase::Unloadable(error), _) => div()
                .text_color(t.text_error)
                .child(selectable_text(
                    "order-unloadable",
                    format!("These tracks could not be read: {error}"),
                ))
                .into_any_element(),
            (_, Some(loaded)) => v_flex()
                .gap_3()
                .child(self.render_track_order_lookup(screen, loaded.len(), cx))
                .child(self.render_track_order_table(screen, loaded, &evaluation, has_changes, cx))
                .into_any_element(),
            (_, None) => div().into_any_element(),
        };

        let footer_message: gpui::AnyElement = match &screen.phase {
            TrackOrderPhase::Failed(error) => div()
                .line_clamp(3)
                .text_color(t.text_error)
                .child(selectable_text("order-save-error", error.clone()))
                .into_any_element(),
            _ if !screen.conflicts.is_empty() => warning_note(
                "Track or disc numbers changed on another device while you edited. Nothing was \
                 saved; conflicting fields show the new values. Save again to write your changes.",
            ),
            _ if screen.discard_armed() => div()
                .text_color(t.warning)
                .child(selectable_text(
                    "order-discard-hint",
                    "Press Esc again to discard your changes.",
                ))
                .into_any_element(),
            _ if !evaluation.duplicate_positions.is_empty() => {
                let (disc, track) = evaluation.duplicate_positions[0];
                let multi = screen
                    .loaded
                    .as_deref()
                    .is_some_and(|l| l.iter().any(|d| d.track.disc_number.is_some()))
                    || evaluation
                        .rows
                        .iter()
                        .any(|r| matches!(r.disc, Ok(Some(_))));
                let pos = if multi {
                    format!("Disc {disc}, track {track}")
                } else {
                    format!("Track {track}")
                };
                warning_note(format!(
                    "{pos} is assigned to more than one track. Review before saving."
                ))
            }
            _ => div()
                .line_clamp(3)
                .text_color(t.text_faint)
                .child(
                    "Nothing is written until you click Save. Changes sync to your other devices.",
                )
                .into_any_element(),
        };

        let actions = vec![
            secondary_button(
                "care-skip",
                "Skip",
                (!screen.is_saving()).then(|| -> OnClick {
                    Box::new(cx.listener(|this, _: &ClickEvent, window, cx| {
                        this.care_skip(window, cx);
                    }))
                }),
            ),
            primary_button(
                "track-order-save",
                if screen.is_saving() {
                    "Saving…"
                } else {
                    "Save"
                },
                can_save.then(|| -> OnClick {
                    Box::new(cx.listener(|this, _: &ClickEvent, window, cx| {
                        this.save_care_track_order(window, cx);
                    }))
                }),
            ),
        ];

        v_flex()
            .size_full()
            .gap_3()
            .child(header)
            .child(
                div()
                    .id("care-track-order-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(body),
            )
            .child(
                dialog_footer(Some(footer_message), actions)
                    .pt(px(12.))
                    .border_t_1()
                    .border_color(t.divider),
            )
            .into_any_element()
    }

    fn render_track_order_lookup(
        &self,
        screen: &TrackOrderScreen,
        local_count: usize,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let t = theme();
        let Some(lookup) = &screen.lookup else {
            return div()
                .text_xs()
                .text_color(t.text_muted)
                .child(selectable_text(
                    "order-lookup-no-album",
                    "These tracks have no album name to search on MusicBrainz; enter track numbers manually.",
                ))
                .into_any_element();
        };

        let query = format!("\"{} – {}\"", lookup.artist, lookup.album);
        let search_button = match &lookup.state {
            LookupState::NotSearched => secondary_button(
                "track-order-mb-search",
                "Suggest from MusicBrainz",
                (!screen.is_busy()).then(|| -> OnClick {
                    Box::new(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.search_care_tracklists(cx);
                    }))
                }),
            ),
            LookupState::Searching => secondary_button("track-order-mb-search", "Searching…", None),
            LookupState::Done | LookupState::Failed(_) => secondary_button(
                "track-order-mb-search",
                "Search again",
                (!screen.is_busy()).then(|| -> OnClick {
                    Box::new(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.search_care_tracklists(cx);
                    }))
                }),
            ),
        };

        let intro = h_flex()
            .gap_2()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_xs()
                    .text_color(t.text_muted)
                    .child(selectable_text(
                        "order-lookup-intro",
                        format!(
                            "Searches MusicBrainz for {query} and matches titles locally. Nothing else about your library is sent."
                        ),
                    )),
            )
            .child(search_button);

        let status: Option<gpui::AnyElement> = match &lookup.state {
            LookupState::NotSearched => None,
            LookupState::Searching => Some(
                h_flex()
                    .gap_2()
                    .text_xs()
                    .text_color(t.text_muted)
                    .child(spinner("track-order-mb-spinner", 14., t.accent))
                    .child(selectable_text(
                        "order-lookup-status",
                        if lookup.candidates.is_empty() {
                            "Looking up releases on MusicBrainz…".to_owned()
                        } else {
                            format!(
                                "{} release(s) checked, looking for more…",
                                lookup.candidates.len()
                            )
                        },
                    ))
                    .into_any_element(),
            ),
            LookupState::Failed(error) => Some(
                div()
                    .text_xs()
                    .text_color(t.text_error)
                    .child(selectable_text(
                        "order-lookup-status",
                        format!(
                            "MusicBrainz lookup failed: {error}. You can enter track numbers manually."
                        ),
                    ))
                    .into_any_element(),
            ),
            LookupState::Done if lookup.candidates.is_empty() => Some(
                div()
                    .text_xs()
                    .text_color(t.text_muted)
                    .child(selectable_text(
                        "order-lookup-status",
                        format!(
                            "No releases with a tracklist were found on MusicBrainz for {query}. You can enter track numbers manually."
                        ),
                    ))
                    .into_any_element(),
            ),
            LookupState::Done => match (&lookup.resolution, lookup.selected) {
                (TrackOrderResolution::NoMatch, _) => Some(warning_note(format!(
                    "Found {} release(s) on MusicBrainz, but none of the track titles matched this album. Enter track numbers manually.",
                    lookup.candidates.len()
                ))),
                (TrackOrderResolution::Ambiguous(_), None) => Some(warning_note(
                    "Multiple MusicBrainz editions match with different track or disc orders. Choose an edition below to fill in the numbers.",
                )),
                (_, Some(selected)) => {
                    let candidate = &lookup.candidates[selected];
                    let matched = candidate.assignments.len();
                    let unmatched = candidate.unmatched_tracks.len();
                    if unmatched > 0 {
                        Some(warning_note(format!(
                            "Matched {matched} of {local_count} tracks from \"{}\". Fill in the remaining {unmatched} manually or pick another edition.",
                            candidate.release.release_title
                        )))
                    } else {
                        Some(
                            div()
                                .text_xs()
                                .text_color(t.text_secondary)
                                .child(selectable_text(
                                    "order-lookup-status",
                                    format!(
                                        "Pre-filled {matched} of {local_count} tracks from \"{}\". Review below and click Save.",
                                        candidate.release.release_title
                                    ),
                                ))
                                .into_any_element(),
                        )
                    }
                }
                (TrackOrderResolution::Suggested(_), None) => Some(
                    div()
                        .text_xs()
                        .text_color(t.text_muted)
                        .child(selectable_text(
                            "order-lookup-status",
                            "Choose a MusicBrainz edition below to fill in the numbers.",
                        ))
                        .into_any_element(),
                ),
            },
        };

        let editions = (!lookup.candidates.is_empty()).then(|| {
            let ambiguous_set: HashSet<usize> = match &lookup.resolution {
                TrackOrderResolution::Ambiguous(indices) => indices.iter().copied().collect(),
                _ => HashSet::new(),
            };
            v_flex()
                .gap_1()
                .children(
                    lookup
                        .candidates
                        .iter()
                        .enumerate()
                        .map(|(index, candidate)| {
                            let release = &candidate.release;
                            let selected = lookup.selected == Some(index);
                            let matched = candidate.assignments.len();
                            let title = if release.disambiguation.is_empty() {
                                release.release_title.clone()
                            } else {
                                format!("{} ({})", release.release_title, release.disambiguation)
                            };
                            let mut parts = Vec::new();
                            if !release.artist_credit.is_empty() {
                                parts.push(release.artist_credit.clone());
                            }
                            if let Some(date) = &release.date {
                                parts.push(date.clone());
                            }
                            if let Some(country) = &release.country {
                                parts.push(country.clone());
                            }
                            if let Some(format) = &release.format {
                                parts.push(format.clone());
                            }
                            if release.disc_count > 1 {
                                parts.push(format!("{} discs", release.disc_count));
                            }
                            parts.push(format!("{} tracks", release.track_count));
                            parts.push(format!("MBID {}", release.release_mbid));

                            let match_badge = if matched == local_count && local_count > 0 {
                                badge(format!("{matched}/{local_count} matched"), t.success)
                            } else if matched > 0 {
                                badge(format!("{matched}/{local_count} matched"), t.warning)
                            } else {
                                badge("0 matched", t.text_muted)
                            };

                            let action: gpui::AnyElement = if selected {
                                badge("Applied", t.accent)
                            } else if matched == 0 {
                                div()
                                    .text_xs()
                                    .text_color(t.text_muted)
                                    .child(selectable_text(("order-no-match", index), "No match"))
                                    .into_any_element()
                            } else {
                                secondary_button(
                                    ("track-order-edition-use", index),
                                    "Use edition",
                                    (!screen.is_busy()).then(|| -> OnClick {
                                        Box::new(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                            if let Some(screen) = this.care_track_order_mut() {
                                                if let Some(lookup) = screen.lookup.as_mut() {
                                                    lookup.task = None;
                                                    if matches!(
                                                        lookup.state,
                                                        LookupState::Searching
                                                    ) {
                                                        lookup.state = LookupState::Done;
                                                    }
                                                }
                                                screen.apply_candidate(index, cx);
                                            }
                                            cx.notify();
                                        }))
                                    }),
                                )
                            };

                            h_flex()
                                .id(("track-order-edition", index))
                                .gap_2()
                                .px(px(8.))
                                .py(px(6.))
                                .rounded_sm()
                                .border_1()
                                .border_color(if selected {
                                    t.accent
                                } else if ambiguous_set.contains(&index)
                                    && lookup.selected.is_none()
                                {
                                    t.warning
                                } else {
                                    t.divider
                                })
                                .when(selected, |row| row.bg(t.bg_active))
                                .child(
                                    v_flex()
                                        .flex_1()
                                        .min_w_0()
                                        .gap(px(2.))
                                        .child(div().truncate().child(selectable_text(
                                            ("order-release-title", index),
                                            title,
                                        )))
                                        .child(
                                            div()
                                                .truncate()
                                                .text_size(rems(11. / 16.))
                                                .text_color(t.text_muted)
                                                .child(selectable_text(
                                                    ("order-release-details", index),
                                                    parts.join(" · "),
                                                )),
                                        ),
                                )
                                .child(match_badge)
                                .child(action)
                        }),
                )
                .child(
                    div()
                        .text_size(rems(11. / 16.))
                        .text_color(t.text_faint)
                        .child(selectable_text(
                            "order-attribution",
                            "Release data from MusicBrainz.",
                        )),
                )
        });

        v_flex()
            .gap_2()
            .p(px(10.))
            .rounded_sm()
            .border_1()
            .border_color(t.divider)
            .child(intro)
            .children(status)
            .children(editions)
            .into_any_element()
    }

    fn render_track_order_table(
        &self,
        screen: &TrackOrderScreen,
        loaded: &[TrackDetails],
        evaluation: &TrackOrderEvaluation,
        has_changes: bool,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let t = theme();
        let revert = (has_changes && !screen.is_busy()).then(|| {
            link_button(
                "track-order-revert-all",
                "Revert all",
                Some(Box::new(cx.listener(|this, _: &ClickEvent, _, cx| {
                    if let Some(screen) = this.care_track_order_mut() {
                        screen.revert_all(cx);
                    }
                    cx.notify();
                }))),
            )
        });

        let header = h_flex()
            .gap_2()
            .pb(px(4.))
            .text_xs()
            .text_color(t.text_muted)
            .child(div().w(px(2.)).flex_none())
            .child(div().w(px(58.)).flex_none().child("Disc"))
            .child(div().w(px(64.)).flex_none().child("Track"))
            .child(div().flex_1().min_w_0().child("Title"))
            .child(div().w(px(52.)).flex_none().text_right().child("Length"))
            .children(revert);

        v_flex()
            .child(header)
            .children(
                screen
                    .rows
                    .iter()
                    .zip(loaded.iter())
                    .zip(evaluation.rows.iter())
                    .enumerate()
                    .map(|(index, ((row, details), eval))| {
                        let invalid = eval.disc.is_err() || eval.track.is_err();
                        let error_msg = eval.track.err().or_else(|| eval.disc.err());
                        let conflict = screen.conflicts.iter().any(|(id, _)| id == &row.track_id);
                        let duration = details
                            .track
                            .duration_seconds
                            .map_or_else(|| "—".to_owned(), |s| format_seconds(u64::from(s)));

                        h_flex()
                            .id(("track-order-row", index))
                            .gap_2()
                            .py(px(4.))
                            .border_t_1()
                            .border_color(t.divider)
                            .child(div().w(px(2.)).h(px(26.)).flex_none().when(
                                eval.dirty || invalid || conflict,
                                |bar| {
                                    bar.bg(if invalid {
                                        t.text_error
                                    } else if conflict {
                                        t.warning
                                    } else {
                                        t.field_dirty
                                    })
                                },
                            ))
                            .child(div().w(px(58.)).flex_none().child(row.disc_input.clone()))
                            .child(div().w(px(64.)).flex_none().child(row.track_input.clone()))
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .child(
                                        h_flex()
                                            .gap_2()
                                            .child(div().flex_1().min_w_0().truncate().child(
                                                selectable_text(
                                                    "order-track-title",
                                                    details.track.title.clone(),
                                                ),
                                            ))
                                            .when(row.matched == Some(false), |this| {
                                                this.child(badge("Unmatched", t.warning))
                                            })
                                            .when(
                                                row.matched.is_none()
                                                    && row.was_missing
                                                    && matches!(eval.track, Ok(None)),
                                                |this| this.child(badge("Missing", t.text_muted)),
                                            ),
                                    )
                                    .children(error_msg.map(|error| {
                                        div()
                                            .text_size(rems(11. / 16.))
                                            .text_color(t.text_error)
                                            .child(selectable_text("order-row-error", error))
                                    })),
                            )
                            .child(
                                mono(h_flex())
                                    .w(px(52.))
                                    .flex_none()
                                    .justify_end()
                                    .text_xs()
                                    .text_color(t.text_muted)
                                    .child(selectable_text("order-track-duration", duration)),
                            )
                    }),
            )
            .into_any_element()
    }
}
