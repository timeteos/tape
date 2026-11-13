use crate::{components::modal::modal_layer, root::TapeRoot, theme::theme};
use gpui::{Context, div, prelude::*, px};
use tape_app::{AppCommand, PlaybackCommand};

impl TapeRoot {
    pub(crate) fn render_playback_confirmation(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let Some(request_id) = self.tracklist_view.replacement else {
            return div().into_any_element();
        };
        let t = theme();
        let card=div().w(px(420.)).p_4().bg(t.bg_surface).border_1().border_color(t.border_modal)
            .rounded_lg().shadow_lg().flex().flex_col().gap_3().text_color(t.text_primary)
            .child(div().font_weight(gpui::FontWeight::SEMIBOLD).child("Replace the tracklist?"))
            .child("Erase the current tracklist, including history and added tracks, and play the new selection?")
            .child(div().flex().justify_end().gap_2()
                .child(Self::ghost_text_button("cancel-playback-replacement","Cancel",cx.listener(move |this,_,_,cx|{
                    this.dispatch(AppCommand::Playback(PlaybackCommand::ConfirmTracklistReplacement{request_id,replace:false}));cx.notify();
                })))
                .child(Self::ghost_text_button("confirm-playback-replacement","Erase and play",cx.listener(move |this,_,_,cx|{
                    this.dispatch(AppCommand::Playback(PlaybackCommand::ConfirmTracklistReplacement{request_id,replace:true}));cx.notify();
                }))));
        modal_layer("playback-replacement-backdrop", card, None)
    }
}
