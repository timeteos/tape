use super::*;
use crate::Item;
use tape_core::ops::{DeviceId, OpId, TrackId};

#[test]
fn ordered_events_are_token_scoped_and_closed_removes_the_sender() {
    let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel();
    events().insert(-1, sender);
    player_event(
        -2,
        NativePlayerEvent::Started {
            id: 100,
            generation: 7,
        },
    );
    player_event(
        -1,
        NativePlayerEvent::Window {
            seq: 4,
            applied: true,
        },
    );
    player_event(
        -1,
        NativePlayerEvent::Started {
            id: u64::MAX,
            generation: 7,
        },
    );
    assert_eq!(
        receiver.try_recv().unwrap(),
        PlayerEvent::Window {
            seq: 4,
            applied: true
        }
    );
    assert_eq!(
        receiver.try_recv().unwrap(),
        PlayerEvent::Started {
            id: u64::MAX,
            generation: 7
        }
    );
    player_event(
        -1,
        NativePlayerEvent::Command {
            command: PlayerCommand::Seek {
                id: u64::MAX,
                generation: 7,
                ms: 1234,
            },
        },
    );
    assert_eq!(
        receiver.try_recv().unwrap(),
        PlayerEvent::Seek {
            id: u64::MAX,
            generation: 7,
            position_ms: 1234,
        }
    );
    player_event(-1, NativePlayerEvent::Closed);
    player_event(
        -1,
        NativePlayerEvent::Ended {
            id: u64::MAX,
            generation: 7,
        },
    );
    assert!(receiver.is_closed());
    assert!(receiver.try_recv().is_err());
}

#[test]
fn identities_and_local_metadata_survive_conversion() {
    let record = PlayerWindow::from(Window {
        items: vec![Item {
            id: u64::MAX,
            track: TrackId(OpId::new(DeviceId(1), 1)),
            path: "/local/a\"雪.wav".into(),
            title: "a\"雪".into(),
            artist: "artist".into(),
            album: Some("album".into()),
            cover: Some("/local/cover.jpg".into()),
            duration_ms: Some(1234),
            gain: 0.5,
        }],
        current: 0,
        if_playing: Some(u64::MAX),
        generation: u64::MAX,
        seq: 99,
    });
    assert_eq!(record.seq, 99);
    assert_eq!(record.generation, u64::MAX);
    assert_eq!(record.if_playing, Some(u64::MAX));
    let item = &record.items[0];
    assert_eq!(item.id, u64::MAX);
    assert_eq!(item.path, "/local/a\"雪.wav");
    assert_eq!(item.title, "a\"雪");
    assert_eq!(item.artist, "artist");
    assert_eq!(item.album.as_deref(), Some("album"));
    assert_eq!(item.cover.as_deref(), Some("/local/cover.jpg"));
    assert_eq!(item.duration_ms, Some(1234));
    assert_eq!(item.gain, 0.5);
}

#[test]
fn empty_window_and_no_condition() {
    let record = PlayerWindow::from(Window {
        items: vec![],
        current: 0,
        if_playing: None,
        generation: 0,
        seq: 1,
    });
    assert_eq!(record.if_playing, None);
    assert!(record.items.is_empty());
}
