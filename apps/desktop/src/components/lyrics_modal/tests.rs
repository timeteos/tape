use std::sync::Arc;

use tape_app::{LyricCue, LyricTimeUnit, PlayerVersion, PlayerViewModel, TimedLyrics, TrackLyrics};
use tape_core::TrackId;

use super::{
    LyricsModal, LyricsMode, TimedEntry, active_timed_index, can_switch_mode, normalize_plain_text,
    plain_display_text, timed_as_plain_text, timed_entries, track_subtitle,
};

fn ms_timed(cues: &[(u32, &str)]) -> TimedLyrics {
    TimedLyrics {
        unit: LyricTimeUnit::Milliseconds,
        cues: cues
            .iter()
            .map(|(timestamp, text)| LyricCue {
                timestamp: *timestamp,
                text: (*text).to_owned(),
            })
            .collect(),
    }
}

fn mpeg_timed(cues: &[(u32, &str)]) -> TimedLyrics {
    TimedLyrics {
        unit: LyricTimeUnit::MpegFrames,
        cues: cues
            .iter()
            .map(|(timestamp, text)| LyricCue {
                timestamp: *timestamp,
                text: (*text).to_owned(),
            })
            .collect(),
    }
}

fn player_with(id: &str, version: PlayerVersion, lyrics: Option<TrackLyrics>) -> PlayerViewModel {
    PlayerViewModel {
        version,
        track_id: Some(TrackId(id.to_owned())),
        title: format!("Title {id}"),
        artist: "Artist".to_owned(),
        album: Some("Album".to_owned()),
        lyrics: lyrics.map(Arc::new),
        ..PlayerViewModel::default()
    }
}

#[test]
fn plain_text_normalizes_line_endings_and_preserves_stanzas() {
    assert_eq!(
        normalize_plain_text("\r\nFirst line é\r\n\r\nSecond verse\rThird line\n\n"),
        "First line é\n\nSecond verse\nThird line"
    );
}

#[test]
fn timed_entries_handles_line_per_cue_without_newlines() {
    let timed = ms_timed(&[(1_000, " First line "), (4_000, ""), (8_500, "Second line")]);
    assert_eq!(
        timed_entries(&timed.cues),
        vec![
            TimedEntry::Line {
                timestamp_ms: 1_000,
                text: "First line".to_owned(),
            },
            TimedEntry::Pause {
                timestamp_ms: 4_000,
            },
            TimedEntry::Line {
                timestamp_ms: 8_500,
                text: "Second line".to_owned(),
            },
        ]
    );
}

#[test]
fn timed_entries_groups_syllables_and_preserves_stanza_breaks() {
    let timed = ms_timed(&[
        (1_000, "Hel"),
        (1_250, "lo "),
        (1_500, "world\r\n\r\n"),
        (4_000, "Next "),
        (4_300, "verse\n"),
    ]);
    assert_eq!(
        timed_entries(&timed.cues),
        vec![
            TimedEntry::Line {
                timestamp_ms: 1_000,
                text: "Hello world".to_owned(),
            },
            TimedEntry::Break,
            TimedEntry::Line {
                timestamp_ms: 4_000,
                text: "Next verse".to_owned(),
            },
        ]
    );
}

#[test]
fn timed_entries_handles_leading_newlines_without_leading_break() {
    let timed = ms_timed(&[(0, "\nLine one"), (2_500, "\nLine two")]);
    assert_eq!(
        timed_entries(&timed.cues),
        vec![
            TimedEntry::Line {
                timestamp_ms: 0,
                text: "Line one".to_owned(),
            },
            TimedEntry::Line {
                timestamp_ms: 2_500,
                text: "Line two".to_owned(),
            },
        ]
    );
}

#[test]
fn mpeg_frame_cues_render_as_readable_plain_text() {
    let timed = mpeg_timed(&[(12, "Opening line"), (48, ""), (96, "Closing line")]);
    assert_eq!(timed_as_plain_text(&timed), "Opening line\n\nClosing line");

    let lyrics = TrackLyrics::from_stored(None, Some(timed)).unwrap();
    assert_eq!(LyricsMode::default_for(&lyrics), LyricsMode::Plain);
    assert!(!can_switch_mode(&lyrics));
    assert_eq!(
        plain_display_text(&lyrics).as_deref(),
        Some("Opening line\n\nClosing line")
    );
}

#[test]
fn mode_switching_only_when_both_plain_and_millisecond_cues_exist() {
    let both_ms = TrackLyrics::from_stored(
        Some("Plain text".to_owned()),
        Some(ms_timed(&[(0, "Synced line")])),
    )
    .unwrap();
    assert_eq!(LyricsMode::default_for(&both_ms), LyricsMode::Synced);
    assert!(can_switch_mode(&both_ms));
    assert_eq!(plain_display_text(&both_ms).as_deref(), Some("Plain text"));

    let both_mpeg = TrackLyrics::from_stored(
        Some("Plain text".to_owned()),
        Some(mpeg_timed(&[(10, "Frame cue")])),
    )
    .unwrap();
    assert_eq!(LyricsMode::default_for(&both_mpeg), LyricsMode::Plain);
    assert!(!can_switch_mode(&both_mpeg));
    assert_eq!(
        plain_display_text(&both_mpeg).as_deref(),
        Some("Plain text")
    );

    let timed_only = TrackLyrics::from_stored(None, Some(ms_timed(&[(0, "Synced")]))).unwrap();
    assert_eq!(LyricsMode::default_for(&timed_only), LyricsMode::Synced);
    assert!(!can_switch_mode(&timed_only));
}

#[test]
fn active_timed_index_tracks_position_and_clears_on_pause() {
    let entries = vec![
        TimedEntry::Line {
            timestamp_ms: 1_500,
            text: "First".to_owned(),
        },
        TimedEntry::Line {
            timestamp_ms: 4_000,
            text: "Second".to_owned(),
        },
        TimedEntry::Pause {
            timestamp_ms: 6_000,
        },
        TimedEntry::Break,
        TimedEntry::Line {
            timestamp_ms: 9_000,
            text: "Third".to_owned(),
        },
    ];

    assert_eq!(active_timed_index(&entries, 0), None);
    assert_eq!(active_timed_index(&entries, 1_499), None);
    assert_eq!(active_timed_index(&entries, 1_500), Some(0));
    assert_eq!(active_timed_index(&entries, 3_999), Some(0));
    assert_eq!(active_timed_index(&entries, 4_000), Some(1));
    assert_eq!(active_timed_index(&entries, 6_000), None);
    assert_eq!(active_timed_index(&entries, 8_999), None);
    assert_eq!(active_timed_index(&entries, 9_000), Some(4));
}

#[test]
fn modal_sync_resets_on_track_change_and_closes_when_lyrics_absent() {
    let track_a = player_with(
        "a",
        PlayerVersion::default(),
        TrackLyrics::from_stored(
            Some("Plain A".to_owned()),
            Some(ms_timed(&[(0, "Synced A")])),
        ),
    );
    let mut modal = LyricsModal::for_player(&track_a).expect("track A has lyrics");
    assert_eq!(modal.mode, LyricsMode::Synced);
    assert!(modal.follows_playback(Some(&track_a)));

    // User switches to Plain; same track updates preserve the choice.
    modal.mode = LyricsMode::Plain;
    assert!(modal.sync_with_player(Some(&track_a)));
    assert_eq!(modal.mode, LyricsMode::Plain);
    assert!(!modal.follows_playback(Some(&track_a)));

    // Switching to another track with millisecond lyrics resets back to Synced.
    let track_b = player_with(
        "b",
        PlayerVersion::default(),
        TrackLyrics::from_stored(None, Some(ms_timed(&[(0, "Synced B")]))),
    );
    assert!(modal.sync_with_player(Some(&track_b)));
    assert_eq!(modal.track_id, Some(TrackId("b".to_owned())));
    assert_eq!(modal.mode, LyricsMode::Synced);
    assert!(modal.follows_playback(Some(&track_b)));

    // Switching to a track without lyrics closes the modal.
    let track_c = player_with("c", PlayerVersion::default(), None);
    assert!(!modal.sync_with_player(Some(&track_c)));

    // Stopping playback closes the modal.
    assert!(!modal.sync_with_player(None));
}

#[test]
fn subtitle_formats_artist_and_album() {
    let mut player = PlayerViewModel {
        artist: "Miles Davis".to_owned(),
        album: Some("Kind of Blue".to_owned()),
        ..PlayerViewModel::default()
    };
    assert_eq!(
        track_subtitle(&player).as_deref(),
        Some("Miles Davis — Kind of Blue")
    );
    player.album = None;
    assert_eq!(track_subtitle(&player).as_deref(), Some("Miles Davis"));
    player.artist.clear();
    player.album = Some("Solo Album".to_owned());
    assert_eq!(track_subtitle(&player).as_deref(), Some("Solo Album"));
    player.album = None;
    assert_eq!(track_subtitle(&player), None);
}
