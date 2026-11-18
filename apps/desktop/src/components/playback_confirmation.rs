use crate::components::ui::{link_button, modal_card, modal_layer};
use crate::root::TapeRoot;
use crate::theme::theme;
use gpui::{Context, div, prelude::*, px};
use tape_app::{AppCommand, PlaybackCommand};

impl TapeRoot {
    pub(crate) fn render_playback_confirmation(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let Some(request_id) = self.tracklist_view.replacement else {
            return div().into_any_element();
        };
        let button = |id, label, replace| {
            link_button(
                id,
                label,
                Some(Box::new(cx.listener(move |this, _, _, cx| {
                    this.dispatch(AppCommand::Playback(
                        PlaybackCommand::ConfirmTracklistReplacement {
                            request_id,
                            replace,
                        },
                    ));
                    cx.notify();
                }))),
            )
        };
        let card = modal_card(420.)
            .p(px(16.))
            .gap_3()
            .text_color(theme().text_primary)
            .child(div().font_weight(gpui::FontWeight::SEMIBOLD).child("Replace the tracklist?"))
            .child("Erase the current tracklist, including history and added tracks, and play the new selection?")
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(button("cancel-playback-replacement", "Cancel", false))
                    .child(button("confirm-playback-replacement", "Erase and play", true)),
            );
        modal_layer("playback-replacement-backdrop", card, None)
    }
}
