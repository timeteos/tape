//! The artists field: one row per artist, or the choice among the different
//! lists of several tracks.

use gpui::prelude::*;
use gpui::{ClickEvent, Context, Focusable, Window, div, px, rems};
use tape_core::ops::{MAX_TRACK_ARTISTS, UNKNOWN_ARTIST};

use super::super::draft::{ArtistsMode, artists_from_rows};
use super::super::{Evaluation, MetadataEditor};
use crate::components::ui::{
    Key, OnClick, StripForm, field_label, h_flex, key_strip, link_button, mono, v_flex,
};
use crate::root::TapeRoot;
use crate::theme::theme;

/// A click that changes the editor.
fn act(
    cx: &mut Context<TapeRoot>,
    change: impl Fn(&mut MetadataEditor, &mut Window, &mut Context<TapeRoot>) + 'static,
) -> OnClick {
    Box::new(cx.listener(move |this, _: &ClickEvent, window, cx| {
        if let Some(editor) = this.editor_mut() {
            change(editor, window, cx);
        }
        cx.notify();
    }))
}

impl TapeRoot {
    pub(super) fn render_artists(
        &self,
        editor: &MetadataEditor,
        evaluation: &Evaluation,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let t = theme();
        let artists = &editor.artists;
        let editable = !editor.is_busy();
        let error = evaluation.artists_error.as_ref();
        let changed = evaluation.artists_changed || error.is_some();
        let mixed = artists.lists > 1;
        let rows = artists.rows.len();

        // Back to what the tracks have: the rows as loaded, or the choice.
        let revert =
            ((changed && editable) || (mixed && artists.mode != ArtistsMode::Keep)).then(|| {
                link_button(
                    "editor-artists-revert",
                    if mixed { "Keep" } else { "Revert" },
                    Some(act(cx, |editor, _, cx| {
                        let loaded = editor.loaded.as_deref().unwrap_or_default();
                        editor.artists.load(loaded, false, cx);
                    })),
                )
            });
        let label_row = h_flex()
            .gap_1()
            .child(field_label("Artists"))
            .children((artists.mode == ArtistsMode::Set).then(|| {
                mono(div())
                    .text_size(rems(11. / 16.))
                    .text_color(t.text_faint)
                    .child(format!("{rows} / {MAX_TRACK_ARTISTS}"))
            }))
            .child(div().flex_1())
            .children(revert);

        let body = match artists.mode {
            ArtistsMode::Keep => self.render_mixed_artists(artists.lists, editable, cx),
            mode => {
                let add = Key::new(
                    "editor-artist-add",
                    (editable && rows < MAX_TRACK_ARTISTS).then(|| {
                        act(cx, |editor, window, cx| {
                            editor.artists.push(cx);
                            if let Some(row) = editor.artists.rows.last() {
                                row.name.read(cx).focus_handle(cx).focus(window, cx);
                            }
                        })
                    }),
                )
                .label("+ Add artist");
                let list = artists_from_rows(&artists.texts(cx)).ok();
                let foot = match mode {
                    ArtistsMode::Set => list.map(|list| {
                        let shown = if list.is_empty() {
                            UNKNOWN_ARTIST.to_owned()
                        } else {
                            list.display()
                        };
                        format!("Shown as: {shown}")
                    }),
                    _ => Some("Added to the list of each track".to_owned()),
                };
                v_flex()
                    .gap(px(4.))
                    .children(
                        (0..rows).map(|index| self.render_artist_row(editor, index, editable, cx)),
                    )
                    // Adding to all tracks takes one artist: its row is there.
                    .children(
                        (mode == ArtistsMode::Set)
                            .then(|| h_flex().child(key_strip(StripForm::Bordered, [add]))),
                    )
                    .children(foot.map(|foot| div().text_xs().text_color(t.text_faint).child(foot)))
                    .into_any_element()
            }
        };

        let note = match error {
            Some(error) => Some((error.clone(), t.text_error)),
            None if editor
                .conflicts
                .iter()
                .any(|(_, field)| *field == tape_app::TrackField::Artists) =>
            {
                Some((
                    "Changed on another device: this is the new value".to_owned(),
                    t.warning,
                ))
            }
            None => None,
        };
        v_flex()
            .gap(px(4.))
            .child(label_row)
            .child(
                div()
                    .flex()
                    .child(div().w(px(2.)).flex_none().when(changed, |bar| {
                        bar.bg(if error.is_some() {
                            t.text_error
                        } else {
                            t.field_dirty
                        })
                    }))
                    .child(div().flex_1().min_w_0().child(body)),
            )
            .children(note.map(|(text, color)| div().text_xs().text_color(color).child(text)))
            .into_any_element()
    }

    /// Several tracks with different lists: the box and its three keys.
    fn render_mixed_artists(
        &self,
        lists: usize,
        editable: bool,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let t = theme();
        let key = |id: &'static str, label: &'static str, on_click: Option<OnClick>| {
            Key::new(id, on_click).label(label)
        };
        h_flex()
            .flex_wrap()
            .justify_between()
            .gap_2()
            .p(px(4.))
            .pl(px(8.))
            .border_1()
            .border_color(t.border_input)
            .bg(t.bg_input)
            .rounded_sm()
            .child(
                div()
                    .text_sm()
                    .italic()
                    .text_color(t.text_faint)
                    .child(format!("Mixed — {lists} different lists")),
            )
            .child(key_strip(
                StripForm::Bordered,
                [
                    key("editor-artists-keep", "Keep", None).down(true),
                    key(
                        "editor-artists-set-all",
                        "Set for all…",
                        editable.then(|| {
                            act(cx, |editor, _, cx| {
                                let first = editor
                                    .loaded
                                    .as_ref()
                                    .and_then(|loaded| loaded.first())
                                    .map(|details| details.track.artists.clone())
                                    .unwrap_or_default();
                                editor.artists.set_rows(&first, cx);
                            })
                        }),
                    ),
                    key(
                        "editor-artists-add-all",
                        "Add an artist to all…",
                        editable.then(|| act(cx, |editor, _, cx| editor.artists.add_to_all(cx))),
                    ),
                ],
            ))
            .into_any_element()
    }

    /// One artist: its number, name, sort name and the keys that move or
    /// remove it (not when adding one artist to every track).
    fn render_artist_row(
        &self,
        editor: &MetadataEditor,
        index: usize,
        editable: bool,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let t = theme();
        let artists = &editor.artists;
        let row = &artists.rows[index];
        let keys = (artists.mode == ArtistsMode::Set).then(|| {
            key_strip(
                StripForm::Bordered,
                [
                    Key::new(
                        ("editor-artist-up", index),
                        (editable && index > 0)
                            .then(|| act(cx, move |editor, _, _| editor.artists.move_up(index))),
                    )
                    .label("↑")
                    .tooltip("Move up"),
                    Key::new(
                        ("editor-artist-down", index),
                        (editable && index + 1 < artists.rows.len()).then(|| {
                            act(cx, move |editor, _, _| editor.artists.move_up(index + 1))
                        }),
                    )
                    .label("↓")
                    .tooltip("Move down"),
                    Key::new(
                        ("editor-artist-remove", index),
                        editable.then(|| act(cx, move |editor, _, _| editor.artists.remove(index))),
                    )
                    .label("×")
                    .tooltip("Remove"),
                ],
            )
        });
        h_flex()
            .gap(px(4.))
            .children((artists.mode == ArtistsMode::Set).then(|| {
                mono(div())
                    .w(px(14.))
                    .flex_none()
                    .text_right()
                    .text_size(rems(11. / 16.))
                    .text_color(t.text_faint)
                    .child((index + 1).to_string())
            }))
            .child(div().flex_1().min_w_0().child(row.name.clone()))
            .child(div().flex_1().min_w_0().child(row.sort_name.clone()))
            .children(keys)
            .into_any_element()
    }
}
