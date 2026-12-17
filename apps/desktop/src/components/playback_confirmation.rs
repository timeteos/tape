//! Tracklist replacement confirmation with a selectable prompt.

use crate::components::selectable_text::selectable_text;
use crate::components::ui::{
    OnClick, card, dialog_footer, dialog_header, modal_layer, primary_button, secondary_button,
};
use crate::root::TapeRoot;
use gpui::{Context, div, prelude::*};
use tape_app::{AppCommand, PlaybackCommand};

impl TapeRoot {
    pub(crate) fn render_playback_confirmation(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let Some(request_id) = self.tracklist_view.replacement else {
            return div().into_any_element();
        };
        let answer = |replace| -> OnClick {
            Box::new(cx.listener(move |this, _, _, cx| {
                this.dispatch(AppCommand::Playback(
                    PlaybackCommand::ConfirmTracklistReplacement {
                        request_id,
                        replace,
                    },
                ));
                cx.notify();
            }))
        };
        let card = card(420.)
            .child(dialog_header(self.remote_player_name().map_or_else(|| "Replace the tracklist?".to_owned(), |name| format!("Replace the tracklist on {name}?")), None::<&str>, None))
            .child(div().id("playback-replacement-body").flex_1().min_h_0().overflow_y_scroll()
                .child(selectable_text("playback-replacement-text", "Erase the current tracklist, including history and added tracks, and play the new selection?")))
            .child(dialog_footer(None, [
                secondary_button("cancel-playback-replacement", "Cancel", Some(answer(false))),
                primary_button("confirm-playback-replacement", "Erase and play", Some(answer(true))),
            ]));
        modal_layer("playback-replacement-backdrop", card, None)
    }
}
