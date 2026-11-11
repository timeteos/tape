use gpui::prelude::*;
use gpui::{Context, div, px};
use tape_app::AppCommand;

use crate::components::modal::modal_layer;
use crate::root::TapeRoot;
use crate::theme::theme;

/// What the modal tells about the other copies of the file, and whether it
/// is a warning (this may be the only copy).
fn copies_note(holders: &[String]) -> (String, bool) {
    if holders.is_empty() {
        (
            "No other device has reported this file, so this may be the only copy. \
             The original you imported from, if any, is not touched."
                .to_owned(),
            true,
        )
    } else {
        (
            format!(
                "Also on {}: it can be downloaded again from there.",
                holders.join(", ")
            ),
            false,
        )
    }
}

impl TapeRoot {
    pub(crate) fn render_delete_file_modal(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let Some(modal) = self.delete_file_modal.clone() else {
            return div().into_any_element();
        };
        let t = theme();
        let (note, warning) = copies_note(&modal.holders);
        let playing = self
            .player_view
            .as_ref()
            .and_then(|player| player.track_id.as_ref())
            == Some(&modal.track_id);
        let track_id = modal.track_id.clone();

        let delete = div()
            .id("delete-file-confirm")
            .flex_none()
            .h(px(26.))
            .px(px(10.))
            .rounded_sm()
            .flex()
            .items_center()
            .text_size(px(12.))
            .font_weight(gpui::FontWeight::MEDIUM)
            .bg(t.danger)
            .text_color(t.danger_on_fill)
            .child("Delete file")
            .map(|this| {
                if playing {
                    this.opacity(0.4)
                } else {
                    this.cursor_pointer()
                        .hover(|style| style.bg(theme().danger_fill_hover))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.dispatch(AppCommand::DeleteFiles(tape_app::DownloadScope::Track(
                                track_id.clone(),
                            )));
                            this.close_delete_file_modal();
                            cx.notify();
                        }))
                }
            });

        let card = div()
            .w(px(420.))
            .px_4()
            .py_4()
            .bg(t.bg_surface)
            .border_1()
            .border_color(t.border_modal)
            .rounded_lg()
            .shadow_lg()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child("Delete this file?"),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_color(t.text_secondary)
                            .child(modal.title),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .text_color(t.text_muted)
                    .child("The track stays in the library.")
                    .child(
                        div()
                            .text_color(if warning { t.text_error } else { t.text_muted })
                            .child(note),
                    )
                    .when(playing, |this| this.child("This track is playing")),
            )
            .child(
                div()
                    .flex()
                    .justify_end()
                    .items_center()
                    .gap_2()
                    .child(Self::ghost_text_button(
                        "cancel-delete-file",
                        "Cancel",
                        cx.listener(|this, _, _, cx| {
                            this.close_delete_file_modal();
                            cx.notify();
                        }),
                    ))
                    .child(delete),
            );

        modal_layer(
            "delete-file-modal-backdrop",
            card,
            Some(Box::new(cx.listener(|this, _, _, cx| {
                this.close_delete_file_modal();
                cx.notify();
            }))),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::copies_note;

    #[test]
    fn the_note_names_the_devices_to_download_from_again() {
        let holders = ["Laptop".to_owned(), "Tablet".to_owned()];
        let (note, warning) = copies_note(&holders);
        assert_eq!(
            note,
            "Also on Laptop, Tablet: it can be downloaded again from there."
        );
        assert!(!warning);
    }

    #[test]
    fn the_note_warns_when_no_other_device_has_the_file() {
        let (note, warning) = copies_note(&[]);
        assert!(note.starts_with("No other device has reported this file"));
        assert!(note.ends_with("is not touched."));
        assert!(warning);
    }
}
