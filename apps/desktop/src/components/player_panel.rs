use std::time::Duration;

use gpui::prelude::*;
use gpui::{
    Animation, AnimationExt, ClickEvent, Context, MouseButton, MouseDownEvent, ObjectFit,
    SharedString, canvas, div, ease_out_quint, px, relative, rems,
};
use tape_app::{Page, PlaybackState, Repeat};

use crate::components::ui::{
    FLUSH_KEY_SIZE, Key, StripForm, artwork, h_flex, key_strip, mono, v_flex,
};
use crate::helpers::{format_audio_info, format_millis};
use crate::icons::Icon;
use crate::root::{Overlay, ProgressInteractionState, Surface, TagTarget, TapeRoot};
use crate::theme::theme;

/// The progress bar's thickness at rest, and under the pointer.
const PROGRESS_THIN: f32 = 2.;
const PROGRESS_THICK: f32 = 6.;

impl TapeRoot {
    /// The player bar's height, if it is shown: in a library, with a track.
    pub(crate) fn top_panel_height(&self) -> Option<gpui::Pixels> {
        (self.app_mode == tape_app::TapeMode::App && self.current_track_title().is_some())
            .then_some(px(FLUSH_KEY_SIZE + 1.))
    }

    pub(crate) fn render_top_panel(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let t = theme();
        let Some(player) = self.player_view.as_ref() else {
            return div().into_any_element();
        };

        let Some(title) = self.current_track_title() else {
            return div().into_any_element();
        };

        // Each artist and the album lead to their pages; the artists are
        // joined as `TrackArtists::display` does: ", ", the last two with " & ".
        let artists = &player.artists;
        let album = self
            .current_track_album()
            .map(|title| (title, player.album_id.clone().map(Page::Album)));
        let separator = !player.artist.is_empty() && album.is_some();
        let artist_album = h_flex()
            .flex_1()
            .min_w_0()
            .text_size(rems(13. / 16.))
            .text_color(t.text_muted)
            .when(artists.is_empty(), |row| row.child(player.artist.clone()))
            .children(artists.iter().enumerate().flat_map(|(index, artist)| {
                let join = match index {
                    0 => None,
                    _ if index + 1 == artists.len() => Some(" & "),
                    _ => Some(", "),
                };
                [
                    join.map(|join| {
                        div()
                            .flex_none()
                            .whitespace_nowrap()
                            .child(join)
                            .into_any_element()
                    }),
                    Some(player_link(
                        ("player-artist", index),
                        artist.name.clone().into(),
                        Some(Page::Artist(artist.id.clone())),
                        cx,
                    )),
                ]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
            }))
            .when(separator, |this| {
                this.child(div().flex_none().whitespace_nowrap().child("\u{a0}—\u{a0}"))
            })
            .children(album.map(|(title, page)| player_link("player-album", title, page, cx)));

        let file_info = player
            .audio
            .as_ref()
            .filter(|_| self.settings.player_file_info)
            .map(format_audio_info);

        let progress = self.progress_ratio();
        let duration_ms = player.duration_ms;
        let position_ms = self.progress_display_position_ms();

        let playing = if self.remote.device.is_some() {
            player.position.moving
        } else {
            matches!(player.state, PlaybackState::Playing)
        };
        let play_icon = if playing {
            Icon::PlayerPause
        } else {
            Icon::PlayerPlay
        };

        let elapsed_label = format_millis(position_ms);
        let remaining_label = duration_ms
            .map(|d| format!("−{}", format_millis(d.saturating_sub(position_ms))))
            .unwrap_or_else(|| "--:--".to_owned());

        h_flex()
            .w_full()
            // The keys and the cover take the height above the border.
            .h(px(FLUSH_KEY_SIZE + 1.))
            .flex_none()
            .overflow_hidden()
            .bg(t.bg_header)
            .border_b_1()
            .border_color(t.border)
            // ── Transport (previous, play/pause, next) ──
            .child(key_strip(
                StripForm::FlushLeft,
                [
                    Key::new(
                        "previous-track",
                        Some(Box::new(cx.listener(|this, _, _, cx| {
                            this.previous_track();
                            cx.notify();
                        }))),
                    )
                    .icon(Icon::PlayerPrevious),
                    Key::new(
                        "play-pause",
                        Some(Box::new(cx.listener(|this, _, _, cx| {
                            this.toggle_playback();
                            cx.notify();
                        }))),
                    )
                    .icon(play_icon)
                    .down(playing),
                    Key::new(
                        "next-track",
                        Some(Box::new(cx.listener(|this, _, _, cx| {
                            this.skip_forward();
                            cx.notify();
                        }))),
                    )
                    .icon(Icon::PlayerNext),
                ],
            ))
            // ── Album artwork (square, full height) ──
            .child(artwork(player.artwork.as_ref(), ObjectFit::Contain, || {
                div()
                    .size(px(FLUSH_KEY_SIZE))
                    .flex_none()
                    .bg(theme().artwork_fallback_bg)
            }))
            // ── Track info + progress bar (fills remaining space) ──
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .justify_center()
                    .px(px(12.))
                    .gap(px(7.))
                    // Line 1: title, artist — album, file info
                    .child(
                        h_flex()
                            .gap_2()
                            .child(
                                div()
                                    .min_w_0()
                                    .text_size(rems(13. / 16.))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .truncate()
                                    .child(title),
                            )
                            .child(artist_album)
                            .children(self.remote_player_name().map(|name| {
                                div()
                                    .max_w(px(160.))
                                    .truncate()
                                    .text_xs()
                                    .text_color(t.accent)
                                    .child(name.to_owned())
                            }))
                            .children(file_info.map(|info| {
                                mono(div())
                                    .flex_none()
                                    .text_size(rems(11. / 16.))
                                    .text_color(t.text_faint)
                                    .child(info)
                            })),
                    )
                    // Line 2: elapsed, progress bar, remaining
                    .child(
                        mono(h_flex())
                            .gap_2()
                            .text_size(rems(11. / 16.))
                            .text_color(t.text_muted)
                            .child(div().flex_none().child(elapsed_label))
                            .child(self.render_progress_bar(duration_ms, progress, cx))
                            .child(div().flex_none().child(remaining_label)),
                    ),
            )
            // ── The track's tags, as a row's tag button ──
            .children(player.track_id.clone().map(|track_id| {
                div().flex_none().pr(px(8.)).child(Self::track_tag_button(
                    "player-tags",
                    self.tag_picker_on(&track_id),
                    cx.listener(move |this, event: &gpui::ClickEvent, window, cx| {
                        this.open_tag_picker(
                            TagTarget::Track(track_id.clone()),
                            event.position(),
                            window,
                            cx,
                        );
                    }),
                ))
            }))
            // ── Lyrics, output, repeat and tracklist keys ──
            .child({
                let repeat = self.tracklist_view.repeat;
                let repeat_icon = match repeat {
                    Repeat::One => Icon::RepeatOne,
                    Repeat::Off | Repeat::All => Icon::Repeat,
                };
                let repeat_active = repeat != Repeat::Off;
                let lyrics_open = matches!(self.overlays.last(), Some(Overlay::Lyrics(_)));
                let mut keys = Vec::with_capacity(4);
                if player.has_lyrics() {
                    keys.push(
                        Key::new(
                            "lyrics-open",
                            Some(Box::new(cx.listener(|this, _, window, cx| {
                                this.open_lyrics_modal(window, cx);
                            }))),
                        )
                        .icon(Icon::MessageLines)
                        .tooltip("Lyrics")
                        .down(lyrics_open),
                    );
                }
                keys.extend([
                    Key::new(
                        "output-picker",
                        Some(Box::new(cx.listener(
                            |this, event: &ClickEvent, window, cx| {
                                this.open_output_menu(event.position(), window, cx);
                            },
                        ))),
                    )
                    .icon(Icon::AudioOn)
                    .tooltip("Choose player and audio output")
                    .down(matches!(self.overlays.last(), Some(Overlay::OutputMenu(_))))
                    .led(self.remote.device.is_some() || !self.outputs.speakers().is_empty()),
                    Key::new(
                        "repeat-toggle",
                        Some(Box::new(cx.listener(|this, _, _, cx| {
                            this.cycle_repeat();
                            cx.notify();
                        }))),
                    )
                    .icon(repeat_icon)
                    .down(repeat_active)
                    .led(repeat_active),
                    Key::new(
                        "queue-toggle",
                        Some(Box::new(cx.listener(|this, _, _, cx| {
                            this.toggle_tracklist_panel();
                            cx.notify();
                        }))),
                    )
                    .icon(Icon::ListPlay)
                    .label(self.tracklist_view.remaining_count().to_string())
                    .tooltip_with_detail(
                        if self.is_tracklist_panel_open {
                            "Hide tracklist"
                        } else {
                            "Show tracklist"
                        },
                        if cfg!(target_os = "macos") {
                            "⌥⌘B"
                        } else {
                            "Ctrl-Alt-B"
                        },
                    )
                    .mono()
                    .down(self.is_tracklist_panel_open)
                    .led(self.is_tracklist_panel_open),
                ]);
                key_strip(StripForm::FlushRight, keys)
            })
            .into_any_element()
    }

    /// A 2px bar, the played part in the accent, that grows to 6px while the
    /// pointer is over it or drags it. Its hit area is taller than the bar.
    fn render_progress_bar(
        &self,
        duration_ms: Option<u64>,
        progress: f32,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let t = theme();
        let area = h_flex().flex_1().min_w_0().h(px(14.));
        let bar = div()
            .relative()
            .w_full()
            .h(px(PROGRESS_THIN))
            .bg(t.border_modal);

        if !duration_ms.is_some_and(|duration_ms| duration_ms > 0) {
            return area.child(bar).into_any_element();
        }

        let expanded = self.progress_hovered
            || matches!(
                self.progress_interaction,
                ProgressInteractionState::Dragging { .. }
            );
        let (from, to) = if expanded {
            (PROGRESS_THIN, PROGRESS_THICK)
        } else {
            (PROGRESS_THICK, PROGRESS_THIN)
        };
        let bar = bar
            .child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left_0()
                    .w(relative(progress.clamp(0.0, 1.0)))
                    .bg(t.accent),
            )
            .with_animation(
                ("progress-thickness", usize::from(expanded)),
                Animation::new(Duration::from_millis(120)).with_easing(ease_out_quint()),
                move |bar, delta| bar.h(px(from + (to - from) * delta)),
            );

        let entity = cx.entity();
        area.id("progress-bar")
            .cursor_pointer()
            .child(bar)
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                this.progress_hovered = *hovered;
                this.surfaces.notify(Surface::PlayerBar, cx);
            }))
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
                    this.surfaces.notify(Surface::PlayerBar, cx);
                }),
            )
            .into_any_element()
    }
}

/// The artist or the album of the playing track: a click opens its page.
fn player_link(
    id: impl Into<gpui::ElementId>,
    text: SharedString,
    page: Option<Page>,
    cx: &mut Context<TapeRoot>,
) -> gpui::AnyElement {
    let title = text.to_string();
    div()
        .id(id)
        .min_w_0()
        .truncate()
        .child(text)
        .when_some(page, |this, page| {
            this.cursor_pointer()
                .hover(|style| style.text_color(theme().text_primary))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.open_detail(page.clone(), &title, cx);
                }))
        })
        .into_any_element()
}
