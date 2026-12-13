//! Metadata editor layout, with selectable read-only metadata and feedback.

use gpui::prelude::*;
use gpui::{ClickEvent, Context, SharedString, div, px, rems};
use tape_app::TrackField;
use tape_core::TrackId;

use super::draft::{Change, display, distinct, initial_text, label};
use super::{DISCARD_WINDOW, EditorOrigin, Evaluation, MetadataEditor, Phase, YearLookup};
use crate::components::selectable_text::selectable_text;
use crate::components::tooltip::Tooltip;
use crate::components::ui::{
    OnClick, card, dialog_footer, dialog_header, field_label, h_flex, link_button, modal_layer,
    primary_button, secondary_button, v_flex, warning_note,
};
use crate::helpers::{format_bytes, format_seconds, tracks_text};
use crate::root::TapeRoot;
use crate::theme::theme;
use crate::{FocusNextField, FocusPreviousField};

mod artists;
mod covers;

impl TapeRoot {
    pub(crate) fn render_metadata_editor(
        &self,
        editor: &MetadataEditor,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let t = theme();
        let count = editor.tracks.len();
        let title = match (&editor.origin, count) {
            (EditorOrigin::Album, _) => "Edit album".to_owned(),
            (EditorOrigin::Artist { .. } | EditorOrigin::ArtistTracks { .. }, _) => {
                "Edit artist".to_owned()
            }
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
                    let artist = first.track.album_credit();
                    match &first.track.album {
                        Some(album) => {
                            format!("{album} · {artist} · {}", tracks_text(loaded.len()))
                        }
                        None => format!("{artist} · {}", tracks_text(loaded.len())),
                    }
                }
                [one] => format!("{} · {}", one.track.title, one.track.artists),
                many => match distinct(many, TrackField::Album).as_slice() {
                    [(Some(album), _)] => format!("{album} · {}", tracks_text(many.len())),
                    _ => tracks_text(many.len()),
                },
            });

        let evaluation = editor.evaluate(cx);
        let card = card(640.)
            .id("metadata-editor")
            .key_context("TapeEditor")
            .track_focus(&editor.focus_handle)
            .on_action(cx.listener(Self::save_edit_action))
            .on_action(cx.listener(|_, _: &FocusNextField, window, cx| window.focus_next(cx)))
            .on_action(cx.listener(|_, _: &FocusPreviousField, window, cx| window.focus_prev(cx)));
        let card = match (&editor.phase, &editor.covers) {
            // The cover screen replaces the whole form, header and footer.
            (Phase::Unloadable(_), _) | (_, None) => {
                let body = match &editor.phase {
                    Phase::Unloadable(error) => div()
                        .text_color(t.text_error)
                        .child(selectable_text(
                            "editor-load-error",
                            format!("These tracks could not be read: {error}"),
                        ))
                        .into_any_element(),
                    _ => self.render_editor_form(editor, &evaluation, cx),
                };
                card.child(dialog_header(title, subtitle, None))
                    .child(
                        div()
                            .id("editor-body")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .child(body),
                    )
                    .child(self.render_editor_footer(editor, &evaluation, cx))
            }
            (_, Some(search)) => card.child(self.render_editor_covers(search, &title, cx)),
        };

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
                            .child(selectable_text(
                                "editor-year-heading",
                                "First release years from MusicBrainz",
                            )),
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
                            .child(
                                div().flex_1().min_w_0().truncate().text_sm().child(
                                    selectable_text(("editor-year-release", index), caption),
                                ),
                            )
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
            .child(selectable_text("editor-year-status", message))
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
            return v_flex()
                .gap_4()
                .child(field(TrackField::Artists, cx))
                .children(
                    editor
                        .artist_images
                        .as_ref()
                        .map(|images| self.render_artist_images_section(editor, images, cx)),
                )
                .into_any_element();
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
            .when(!matches!(editor.origin, EditorOrigin::Album), |this| {
                this.child(field(TrackField::Title, cx))
            })
            .child(self.render_artists(editor, evaluation, cx))
            .child(row(vec![
                field(TrackField::AlbumArtist, cx),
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
                        Some(format_seconds(u64::from(one.track.duration_seconds))),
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
            .children(editor.artist_images.as_ref().map(|images| {
                v_flex()
                    .pb_3()
                    .border_b_1()
                    .border_color(t.divider)
                    .child(self.render_artist_images_section(editor, images, cx))
            }))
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
            .children(info.map(|info| {
                div()
                    .text_xs()
                    .text_color(t.text_faint)
                    .child(selectable_text("editor-audio-info", info))
            }))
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
        let clear: Option<OnClick> =
            (mixed && super::draft::empty_value(field).is_some() && !input.cleared && editable)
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
            .child(field_label(
                if matches!(editor.origin, EditorOrigin::Artist { .. }) {
                    "Artist name"
                } else {
                    label(field)
                },
            ));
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
            .children(note.map(|(text, color)| {
                div()
                    .text_xs()
                    .text_color(color)
                    .child(selectable_text(("editor-field-note", field as usize), text))
            }))
            .into_any_element()
    }

    fn render_editor_footer(
        &self,
        editor: &MetadataEditor,
        evaluation: &Evaluation,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let t = theme();
        let has_changes = !evaluation.edits.is_empty()
            || evaluation.rename.is_some()
            || editor.has_cover_change();
        let can_save = editor.phase == Phase::Editing || matches!(editor.phase, Phase::Failed(_));
        let can_save = can_save && evaluation.valid && has_changes;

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
                Some(Ok(Change::Set(value))) => display(value).map(|value| {
                    let mut chars = value.chars();
                    let mut label: String = chars.by_ref().take(64).collect();
                    if chars.next().is_some() {
                        label.push('…');
                    }
                    label
                }),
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
                .child(selectable_text("editor-save-error", error.clone()))
                .into_any_element(),
            _ if !editor.conflicts.is_empty() => warning_note(format!(
                "{} changed on another device while you edited. Nothing was saved; \
                 the form shows the new values. Save again to write your changes.",
                conflict_fields(&editor.conflicts)
            )),
            _ if armed => div()
                .text_color(t.warning)
                .child(selectable_text(
                    "editor-discard-warning",
                    "Press Esc again to discard your changes.",
                ))
                .into_any_element(),
            _ => match regroup {
                Some(regroup) => warning_note(regroup),
                None => div()
                    .text_color(t.text_muted)
                    .child(selectable_text(
                        "editor-sync-note",
                        "Changes sync to your other devices.",
                    ))
                    .into_any_element(),
            },
        };

        let save_label = if editor.is_finishing_save() {
            "Saving…"
        } else {
            "Save"
        };
        let save: Option<OnClick> = can_save.then(|| -> OnClick {
            Box::new(
                cx.listener(|this, _: &ClickEvent, window, cx| this.save_metadata_edit(window, cx)),
            )
        });
        let cancel: Option<OnClick> = (!editor.is_finishing_save()).then(|| -> OnClick {
            Box::new(cx.listener(|this, _: &ClickEvent, window, cx| this.close_overlay(window, cx)))
        });

        dialog_footer(
            Some(message),
            [
                secondary_button("editor-cancel", "Cancel", cancel),
                primary_button("editor-save", save_label, save),
            ],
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
