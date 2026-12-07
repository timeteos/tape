//! Library care: the tracks of a duplicate group side by side.

use gpui::prelude::*;
use gpui::{ClickEvent, Context, ObjectFit, div, px};
use tape_app::{Finding, TrackDetails, TrackField, TrackValue};

use super::FindingScreen;
use crate::components::metadata_editor::draft::{display, label};
use crate::components::selectable_text::selectable_text;
use crate::components::ui::{
    album_header, artwork_img, dialog_footer, primary_button, secondary_button, v_flex,
};
use crate::helpers::{format_bytes, format_seconds};
use crate::root::TapeRoot;
use crate::theme::theme;

impl TapeRoot {
    /// The tracks of a duplicate group side by side.
    pub(super) fn render_care_compare(
        &self,
        finding: &Finding,
        details: &[TrackDetails],
        screen: &FindingScreen,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let t = theme();
        let key = finding.key.clone();
        v_flex()
            .flex_1()
            .min_h_0()
            .gap_3()
            .child(self.care_subscreen_header("Compare", !screen.busy, cx))
            .child(album_header(
                details.first().and_then(|d| d.artwork.as_ref()),
                finding.subject.clone(),
                finding.reason.clone(),
                None,
            ))
            .child(
                div()
                    .id("care-finding-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(duplicate_table(details)),
            )
            .child(
                dialog_footer(
                    Some(
                        div()
                            .line_clamp(3)
                            .text_color(t.text_faint)
                            .child(selectable_text(
                                "care-finding-note",
                                "Tape does not remove or merge tracks here: both stay in your \
                                 library. To free space, remove a file from this device from \
                                 the track's menu.",
                            ))
                            .into_any_element(),
                    ),
                    [
                        secondary_button(
                            "care-compare-cancel",
                            "Cancel",
                            Some(Box::new(cx.listener(|this, _: &ClickEvent, window, cx| {
                                this.care_back(window, cx)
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
                    ],
                )
                .pt(px(12.))
                .border_t_1()
                .border_color(t.divider),
            )
            .into_any_element()
    }
}

/// A field's value as text; a dash when there is none.
pub(super) fn shown(value: Option<&TrackValue>) -> String {
    match value {
        None => "—".to_owned(),
        Some(TrackValue::Cover { .. }) => "Cover".to_owned(),
        Some(value) => display(value),
    }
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
                .enumerate()
                .map(|(index, value)| {
                    div()
                        .truncate()
                        .text_color(if differs { t.warning } else { t.text_primary })
                        .child(selectable_text((label(field), index), value))
                        .into_any_element()
                })
                .collect(),
        )
    };
    let plain_row = |name: &'static str, value: &dyn Fn(&TrackDetails) -> String| {
        row(
            name,
            shown_tracks
                .iter()
                .enumerate()
                .map(|(index, d)| {
                    div()
                        .truncate()
                        .child(selectable_text((name, index), value(d)))
                        .into_any_element()
                })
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
                match &d.artwork {
                    Some(cover) => thumb
                        .child(artwork_img(cover, |image| {
                            image.object_fit(ObjectFit::Cover)
                        }))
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
            format_seconds(u64::from(d.track.duration_seconds))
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
                    .child(selectable_text(
                        "care-duplicate-overflow",
                        format!("and {} more", details.len() - 3),
                    )),
            )
        })
        .into_any_element()
}
