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

        let album = self
            .current_track_album()
            .unwrap_or_else(|| SharedString::from(""));

        let artist_album = if artist.is_empty() && album.is_empty() {
            SharedString::from("")
        } else if album.is_empty() {
            artist
        } else if artist.is_empty() {
            album
        } else {
            SharedString::from(format!("{} · {}", artist, album))
        };

        let progress = self.progress_ratio();
        let duration_ms = player.duration_ms;
        let position_ms = self.progress_display_position_ms();

        let play_icon = match player.status {
            PlaybackStatus::Playing => Icon::PlayerPause,
            PlaybackStatus::Paused | PlaybackStatus::Stopped => Icon::PlayerPlay,
        };

        let elapsed_label = format_millis(position_ms);
        let total_label = duration_ms
            .map(format_millis)
            .unwrap_or_else(|| "--:--".to_owned());
        let remaining_label = duration_ms
            .map(|d| format_millis(d.saturating_sub(position_ms)))
            .unwrap_or_else(|| "--:--".to_owned());

        div()
            .w_full()
            .h(px(64.))
            .flex_none()
            .overflow_hidden()
            .bg(t.bg_header)
            .border_b_1()
            .border_color(t.border)
            .flex()
            .items_center()
            .gap_3()
            // ── Music controls (previous, play/pause, next) ──
            .child(
                div()
                    .flex_none()
                    .pl_3()
                    .flex()
                    .items_center()
                    .gap_1()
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
            // ── Album artwork (square, full height) ──
            .child(match &player.artwork_path {
                Some(path) => div()
                    .w(px(64.))
                    .h(px(64.))
                    .flex_none()
                    .overflow_hidden()
                    .bg(t.artwork_fallback_bg)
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
                    .w(px(64.))
                    .h(px(64.))
                    .flex_none()
                    .bg(t.artwork_fallback_bg)
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(t.artwork_fallback_text)
                    .child("♪"),
            })
            // ── Track info + progress bar (fills remaining space) ──
            .child(
                div()
                    .flex_1()
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .justify_center()
                    .gap(px(2.))
                    // Row 1: track title (bold)
                    .child(
                        div()
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_sm()
                            .truncate()
                            .child(title),
                    )
                    // Row 2: artist · album
                    .child(
                        div()
                            .text_xs()
                            .text_color(t.text_secondary)
                            .truncate()
                            .child(artist_album),
                    )
                    // Row 3: elapsed / total — progress bar — remaining
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(
                                div()
                                    .flex_none()
                                    .text_xs()
                                    .text_color(t.text_faint)
                                    .child(format!("{} / {}", elapsed_label, total_label)),
                            )
                            .child(div().flex_1().child(self.render_progress_bar(
                                duration_ms,
                                progress,
                                cx,
                            )))
                            .child(
                                div()
                                    .flex_none()
                                    .text_xs()
                                    .text_color(t.text_faint)
                                    .child(remaining_label),
                            ),
                    ),
            )
            // ── Tracklist button ──
            .child(div().flex_none().pr_3().child(Self::icon_button(
                "queue-toggle",
                Icon::PanelTracklist,
                self.is_tracklist_panel_open,
                cx.listener(|this, _, _, cx| {
                    this.toggle_tracklist_panel();
                    cx.notify();
                }),
            )))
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
                .h(px(4.))
                .bg(t.bg_muted)
                .rounded(px(2.))
                .into_any_element();
        };

        let entity = cx.entity();
        div()
            .id("progress-bar")
            .relative()
            .w_full()
            .h(px(4.))
            .bg(t.bg_muted)
            .rounded(px(2.))
            .cursor_pointer()
            .overflow_hidden()
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .h_full()
                    .w(relative(progress.clamp(0.0, 1.0)))
                    .bg(t.accent)
                    .rounded(px(2.)),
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
