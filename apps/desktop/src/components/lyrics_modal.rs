//! Lyrics viewer for the currently playing track.
//!
//! Reads the active track's lyrics directly from `TapeRoot::player_view` so a
//! track change never leaves stale lyrics on screen. Supports plain lyrics,
//! millisecond-synchronized cues (with live playback highlighting and
//! timestamp seek) and MPEG-frame cues.

use gpui::prelude::*;
use gpui::{Context, FontWeight, ScrollHandle, Window, div, px, rems};
use tape_app::{LyricCue, LyricTimeUnit, PlayerVersion, PlayerViewModel, TimedLyrics, TrackLyrics};
use tape_core::TrackId;

use crate::components::selectable_text::selectable_text;
use crate::components::ui::{
    card, chip, dialog_footer, dialog_header, h_flex, modal_layer, mono, secondary_button, v_flex,
};
use crate::helpers::format_millis;
use crate::root::{Overlay, TapeRoot};
use crate::theme::theme;

/// How lyrics are shown when both plain text and millisecond-timed cues exist.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LyricsMode {
    Synced,
    Plain,
}

impl LyricsMode {
    fn default_for(lyrics: &TrackLyrics) -> Self {
        if has_millisecond_cues(lyrics) {
            Self::Synced
        } else {
            Self::Plain
        }
    }

    fn resolve(self, lyrics: &TrackLyrics) -> Self {
        match self {
            Self::Synced if has_millisecond_cues(lyrics) => Self::Synced,
            Self::Plain if lyrics.plain.is_some() || !has_millisecond_cues(lyrics) => Self::Plain,
            _ => Self::default_for(lyrics),
        }
    }
}

/// UI state of the open lyrics modal; the lyrics themselves come live from
/// `TapeRoot::player_view`.
pub(crate) struct LyricsModal {
    track_id: Option<TrackId>,
    version: PlayerVersion,
    mode: LyricsMode,
    scroll: ScrollHandle,
}

impl LyricsModal {
    fn for_player(player: &PlayerViewModel) -> Option<Self> {
        let lyrics = player.lyrics.as_deref()?;
        Some(Self {
            track_id: player.track_id.clone(),
            version: player.version,
            mode: LyricsMode::default_for(lyrics),
            scroll: ScrollHandle::new(),
        })
    }

    /// Reconciles the modal with an updated player view. Returns `false` when
    /// the modal should close (no playing track, or the new track has no lyrics).
    fn sync_with_player(&mut self, player: Option<&PlayerViewModel>) -> bool {
        let Some(player) = player else {
            return false;
        };
        let Some(lyrics) = player.lyrics.as_deref() else {
            return false;
        };
        if self.track_id != player.track_id || self.version != player.version {
            self.track_id = player.track_id.clone();
            self.version = player.version;
            self.mode = LyricsMode::default_for(lyrics);
            self.scroll = ScrollHandle::new();
        } else {
            self.mode = self.mode.resolve(lyrics);
        }
        true
    }

    /// Whether the modal is currently displaying millisecond-synced lyrics that
    /// follow the playback clock.
    pub(crate) fn follows_playback(&self, player: Option<&PlayerViewModel>) -> bool {
        player
            .and_then(|player| player.lyrics.as_deref())
            .is_some_and(|lyrics| {
                self.mode.resolve(lyrics) == LyricsMode::Synced && has_millisecond_cues(lyrics)
            })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum TimedEntry {
    Line {
        timestamp_ms: u32,
        text: String,
    },
    /// Empty cue that clears the active highlight during an instrumental gap.
    Pause {
        timestamp_ms: u32,
    },
    /// Blank stanza separator between lines.
    Break,
}

fn has_millisecond_cues(lyrics: &TrackLyrics) -> bool {
    lyrics
        .timed
        .as_ref()
        .is_some_and(|timed| timed.unit == LyricTimeUnit::Milliseconds)
}

fn can_switch_mode(lyrics: &TrackLyrics) -> bool {
    lyrics.plain.is_some() && has_millisecond_cues(lyrics)
}

fn normalize_plain_text(text: &str) -> String {
    text.replace("\r\n", "\n")
        .replace('\r', "\n")
        .trim_matches('\n')
        .to_owned()
}

/// Groups synchronized cues into display lines, handling both line-per-cue and
/// newline-delimited (including syllable-level) SYLT streams.
fn timed_entries(cues: &[LyricCue]) -> Vec<TimedEntry> {
    let has_newlines = cues.iter().any(|cue| cue.text.contains(['\n', '\r']));
    if !has_newlines {
        return cues
            .iter()
            .map(|cue| {
                let text = cue.text.trim();
                if text.is_empty() {
                    TimedEntry::Pause {
                        timestamp_ms: cue.timestamp,
                    }
                } else {
                    TimedEntry::Line {
                        timestamp_ms: cue.timestamp,
                        text: text.to_owned(),
                    }
                }
            })
            .collect();
    }

    let mut entries = Vec::new();
    let mut current: Option<(u32, String)> = None;
    let flush = |current: &mut Option<(u32, String)>, entries: &mut Vec<TimedEntry>| {
        if let Some((timestamp_ms, raw)) = current.take() {
            let text = raw.trim().to_owned();
            if !text.is_empty() {
                entries.push(TimedEntry::Line { timestamp_ms, text });
            }
        }
    };

    for cue in cues {
        let normalized = cue.text.replace("\r\n", "\n").replace('\r', "\n");
        if normalized.is_empty() {
            flush(&mut current, &mut entries);
            entries.push(TimedEntry::Pause {
                timestamp_ms: cue.timestamp,
            });
            continue;
        }
        let mut parts = normalized.split('\n');
        if let Some(first) = parts.next()
            && !first.is_empty()
        {
            match &mut current {
                Some((_, buf)) => buf.push_str(first),
                None => current = Some((cue.timestamp, first.to_owned())),
            }
        }
        for part in parts {
            let had_current = current.is_some();
            flush(&mut current, &mut entries);
            if !had_current && matches!(entries.last(), Some(TimedEntry::Line { .. })) {
                entries.push(TimedEntry::Break);
            }
            if !part.is_empty() {
                current = Some((cue.timestamp, part.to_owned()));
            }
        }
    }
    flush(&mut current, &mut entries);
    while matches!(entries.last(), Some(TimedEntry::Break)) {
        entries.pop();
    }
    entries
}

/// Converts a timed cue stream (such as MPEG-frame SYLT) into readable plain text.
fn timed_as_plain_text(timed: &TimedLyrics) -> String {
    let mut out = String::new();
    for entry in timed_entries(&timed.cues) {
        match entry {
            TimedEntry::Line { text, .. } => {
                if !out.is_empty() {
                    out.push('\n');
                }
                out.push_str(&text);
            }
            TimedEntry::Break | TimedEntry::Pause { .. } => {
                if !out.is_empty() && !out.ends_with("\n\n") {
                    out.push('\n');
                }
            }
        }
    }
    out
}

/// The plain text to render when not showing millisecond-synced cues.
fn plain_display_text(lyrics: &TrackLyrics) -> Option<String> {
    if let Some(plain) = lyrics.plain.as_deref() {
        return Some(normalize_plain_text(plain));
    }
    lyrics.timed.as_ref().map(timed_as_plain_text)
}

/// Index into `entries` of the lyric line active at `position_ms`.
fn active_timed_index(entries: &[TimedEntry], position_ms: u64) -> Option<usize> {
    let mut best: Option<(u32, Option<usize>)> = None;
    for (index, entry) in entries.iter().enumerate() {
        let (timestamp_ms, active_idx) = match entry {
            TimedEntry::Line { timestamp_ms, .. } => (*timestamp_ms, Some(index)),
            TimedEntry::Pause { timestamp_ms } => (*timestamp_ms, None),
            TimedEntry::Break => continue,
        };
        if u64::from(timestamp_ms) <= position_ms
            && best.is_none_or(|(best_ts, _)| timestamp_ms >= best_ts)
        {
            best = Some((timestamp_ms, active_idx));
        }
    }
    best.and_then(|(_, idx)| idx)
}

fn track_subtitle(player: &PlayerViewModel) -> Option<String> {
    let artist = player.artist.trim();
    let album = player
        .album
        .as_deref()
        .map(str::trim)
        .filter(|album| !album.is_empty());
    match (artist.is_empty(), album) {
        (false, Some(album)) => Some(format!("{artist} — {album}")),
        (false, None) => Some(artist.to_owned()),
        (true, Some(album)) => Some(album.to_owned()),
        (true, None) => None,
    }
}

impl TapeRoot {
    pub(crate) fn open_lyrics_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(modal) = self.player_view.as_ref().and_then(LyricsModal::for_player) else {
            return;
        };
        self.open_overlay(Overlay::Lyrics(modal), window, cx);
    }

    /// Updates or closes an open lyrics overlay after `player_view` changes so
    /// a track change never displays stale lyrics.
    pub(crate) fn sync_lyrics_overlay(&mut self) {
        let player = self.player_view.as_ref();
        self.overlays.retain_mut(|overlay| match overlay {
            Overlay::Lyrics(modal) => modal.sync_with_player(player),
            _ => true,
        });
    }

    pub(crate) fn lyrics_overlay_follows_playback(&self) -> bool {
        self.lyrics_modal()
            .is_some_and(|modal| modal.follows_playback(self.player_view.as_ref()))
    }

    pub(crate) fn render_lyrics_modal(
        &self,
        modal: &LyricsModal,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let Some(player) = self.player_view.as_ref() else {
            return div().into_any_element();
        };
        let Some(lyrics) = player.lyrics.as_deref() else {
            return div().into_any_element();
        };

        let t = theme();
        let mode = modal.mode.resolve(lyrics);
        let switcher = can_switch_mode(lyrics).then(|| {
            h_flex()
                .flex_none()
                .gap_1p5()
                .child(chip(
                    "lyrics-mode-synced",
                    "Synced",
                    mode == LyricsMode::Synced,
                    Box::new(cx.listener(|this, _, _, cx| {
                        if let Some(modal) = this.lyrics_modal_mut() {
                            modal.mode = LyricsMode::Synced;
                            cx.notify();
                        }
                    })),
                ))
                .child(chip(
                    "lyrics-mode-plain",
                    "Plain",
                    mode == LyricsMode::Plain,
                    Box::new(cx.listener(|this, _, _, cx| {
                        if let Some(modal) = this.lyrics_modal_mut() {
                            modal.mode = LyricsMode::Plain;
                            cx.notify();
                        }
                    })),
                ))
        });

        let content =
            match mode {
                LyricsMode::Synced => {
                    let cues = lyrics
                        .timed
                        .as_ref()
                        .map(|timed| timed.cues.as_slice())
                        .unwrap_or(&[]);
                    let entries = timed_entries(cues);
                    let active = active_timed_index(&entries, self.progress_display_position_ms());
                    let can_seek = player.duration_ms.is_some_and(|duration| duration > 0);
                    let version = player.version;

                    v_flex()
                        .gap(px(4.))
                        .children(entries.into_iter().enumerate().map(
                            |(index, entry)| match entry {
                                TimedEntry::Break => {
                                    div().h(px(10.)).flex_none().into_any_element()
                                }
                                TimedEntry::Pause { .. } => {
                                    div().h(px(8.)).flex_none().into_any_element()
                                }
                                TimedEntry::Line { timestamp_ms, text } => {
                                    let is_active = active == Some(index);
                                    let timestamp = mono(div())
                                        .id(("lyrics-cue-time", index))
                                        .w(px(44.))
                                        .flex_none()
                                        .pt(px(2.))
                                        .text_xs()
                                        .text_color(if is_active { t.accent } else { t.text_faint })
                                        .when(can_seek, |el| {
                                            el.cursor_pointer()
                                                .hover(|style| {
                                                    style.text_color(theme().text_primary)
                                                })
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.seek_to(version, u64::from(timestamp_ms));
                                                    cx.notify();
                                                }))
                                        })
                                        .child(format_millis(u64::from(timestamp_ms)));
                                    h_flex()
                                        .items_start()
                                        .gap_3()
                                        .px(px(6.))
                                        .py(px(3.))
                                        .rounded_sm()
                                        .when(is_active, |row| row.bg(t.bg_active))
                                        .child(timestamp)
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .text_sm()
                                                .line_height(rems(20. / 16.))
                                                .text_color(if is_active {
                                                    t.text_primary
                                                } else {
                                                    t.text_secondary
                                                })
                                                .when(is_active, |line| {
                                                    line.font_weight(FontWeight::SEMIBOLD)
                                                })
                                                .child(selectable_text(
                                                    ("lyrics-cue-text", index),
                                                    text,
                                                )),
                                        )
                                        .into_any_element()
                                }
                            },
                        ))
                        .into_any_element()
                }
                LyricsMode::Plain => {
                    let text = plain_display_text(lyrics).unwrap_or_default();
                    div()
                        .text_sm()
                        .line_height(rems(22. / 16.))
                        .text_color(t.text_primary)
                        .child(selectable_text("lyrics-plain-text", text))
                        .into_any_element()
                }
            };

        let body = card(520.)
            .child(dialog_header(
                player.title.clone(),
                track_subtitle(player),
                Some(Box::new(cx.listener(|this, _, window, cx| {
                    this.close_overlay(window, cx);
                }))),
            ))
            .children(switcher)
            .child(
                v_flex()
                    .id("lyrics-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&modal.scroll)
                    .pr(px(4.))
                    .child(content),
            )
            .child(dialog_footer(
                None,
                [secondary_button(
                    "close-lyrics",
                    "Close",
                    Some(Box::new(cx.listener(|this, _, window, cx| {
                        this.close_overlay(window, cx);
                    }))),
                )],
            ));

        modal_layer(
            "lyrics-modal",
            body,
            Some(Box::new(cx.listener(|this, _, window, cx| {
                this.close_overlay(window, cx);
            }))),
        )
    }
}

#[cfg(test)]
mod tests;
