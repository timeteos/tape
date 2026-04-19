use gpui::prelude::*;
use gpui::{
    Context, MouseButton, MouseDownEvent, ObjectFit, SharedString, canvas, div, img, px, relative,
};
use tape_playback::PlaybackStatus;

use crate::helpers::format_millis;
use crate::icons::Icon;
use crate::root::TapeRoot;
use crate::theme::theme;

impl TapeRoot {
    pub(crate) fn render_top_panel(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let t = theme();
        let Some(player) = self.player_view.as_ref() else {
            return div().into_any_element();
        };

        let Some(title) = self.current_track_title() else {
            return div().into_any_element();
        };

        let artist = self
            .current_track_artist()
            .unwrap_or_else(|| SharedString::from(""));

        let progress = self.progress_ratio();

        let duration_ms = player.duration_ms;

        let play_icon = match player.status {
            PlaybackStatus::Playing => Icon::PlayerPause,
            PlaybackStatus::Paused | PlaybackStatus::Stopped => Icon::PlayerPlay,
        };

        div()
            .w_full()
            .h(px(56.))
            .px_3()
            .mb_2()
            .bg(t.bg_header)
            .border_b_1()
            .border_color(t.border)
            .flex()
            .items_center()
            .gap_3()
            .child(match &player.artwork_path {
                Some(path) => div()
                    .w(px(56.))
                    .h_full()
                    .flex_none()
                    .overflow_hidden()
                    .rounded_md()
                    .child(
                        img(path.clone())
                            .size_full()
                            .object_fit(ObjectFit::Cover)
                            .with_fallback(|| {
                                let t = theme();
                                div()
                                    .size_full()
                                    .bg(t.artwork_fallback_bg)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_color(t.artwork_fallback_text)
                                    .child("♪")
                                    .into_any_element()
                            }),
                    ),
                None => div()
                    .w(px(56.))
                    .h_full()
                    .flex_none()
                    .bg(t.artwork_fallback_bg)
                    .rounded_md()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(t.artwork_fallback_text)
                    .child("♪"),
            })
            .child(
                div()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .flex_initial()
                    .flex_basis(t.panel_width)
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .justify_center()
                    .child(
                        div()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .truncate()
                            .child(title),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(t.text_secondary)
                            .truncate()
                            .child(artist),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .gap_2()
                    .child(Self::icon_button(
                        "previous-track",
                        Icon::PlayerPrevious,
                        false,
                        cx.listener(|this, _, _, cx| {
                            this.previous_track();
                            cx.notify();
                        }),
                    ))
                    .child(Self::icon_button(
                        "play-pause",
                        play_icon,
                        matches!(player.status, PlaybackStatus::Playing),
                        cx.listener(|this, _, _, cx| {
                            this.toggle_playback();
                            cx.notify();
                        }),
                    ))
                    .child(Self::icon_button(
                        "next-track",
                        Icon::PlayerNext,
                        false,
                        cx.listener(|this, _, _, cx| {
                            this.skip_forward();
                            cx.notify();
                        }),
                    )),
            )
            .child(
                div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .justify_center()
                    .child(self.render_progress_bar(duration_ms, progress, cx))
                    .child(div().text_xs().text_color(t.text_faint).child(format!(
                            "{} / {}",
                            format_millis(self.progress_display_position_ms()),
                            duration_ms
                                .map(format_millis)
                                .unwrap_or_else(|| "--:--".to_owned())
                        ))),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .gap_2()
                    .child(Self::icon_button(
                        "shuffle-toggle",
                        Icon::PlayerShuffle,
                        self.shuffle_enabled,
                        cx.listener(|this, _, _, cx| {
                            this.shuffle_enabled = !this.shuffle_enabled;
                            cx.notify();
                        }),
                    ))
                    .child(Self::icon_button(
                        "repeat-toggle",
                        Icon::PlayerRepeat,
                        self.repeat_enabled,
                        cx.listener(|this, _, _, cx| {
                            this.repeat_enabled = !this.repeat_enabled;
                            cx.notify();
                        }),
                    ))
                    .child(Self::icon_button(
                        "queue-toggle",
                        Icon::PanelTracklist,
                        self.is_tracklist_panel_open,
                        cx.listener(|this, _, _, cx| {
                            this.toggle_tracklist_panel();
                            cx.notify();
                        }),
                    )),
            )
            .into_any_element()
    }

    pub(crate) fn render_progress_bar(
        &self,
        duration_ms: Option<u64>,
        progress: f32,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let t = theme();

        let Some(_duration_ms) = duration_ms.filter(|duration_ms| *duration_ms > 0) else {
            return div()
                .w_full()
                .h(px(8.))
                .bg(t.bg_muted)
                .rounded_lg()
                .into_any_element();
        };

        let entity = cx.entity();
        div()
            .id("progress-bar")
            .relative()
            .w_full()
            .h(px(8.))
            .bg(t.bg_muted)
            .rounded_lg()
            .cursor_pointer()
            .overflow_hidden()
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .h_full()
                    .w(relative(progress.clamp(0.0, 1.0)))
                    .bg(t.accent),
            )
            .child(
                canvas(
                    {
                        let entity = entity.clone();
                        move |bounds, _window, cx| {
                            entity.update(cx, |this, _| {
                                this.progress_bar_bounds = Some(bounds);
                            });
                        }
                    },
                    |_bounds, _, _window, _cx| {},
                )
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .bottom_0(),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, _, cx| {
                    this.start_progress_drag(event.position);
                    cx.notify();
                }),
            )
            .into_any_element()
    }
}
