use super::*;
use std::path::PathBuf;
use tape_core::ops::{DeviceId, OpId, TrackId};

#[test]
fn decoder_panics_fail_only_the_current_item() {
    for during_seek in [false, true] {
        let item = Item {
            id: 1,
            track: TrackId(OpId::new(DeviceId(1), 1)),
            path: PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../import-export/tests/fixtures/sine.flac"),
            title: String::new(),
            artist: String::new(),
            album: None,
            cover: None,
            duration_ms: Some(1000),
            gain: 1.0,
        };
        let mut engine = Engine::new(48_000, 2);
        engine.set_window(Window {
            seq: 1,
            generation: 7,
            items: vec![item.clone(), Item { id: 2, ..item }],
            current: 0,
            if_playing: None,
        });
        assert_eq!(
            engine.pop_event(),
            Some(PlayerEvent::Window {
                seq: 1,
                applied: true
            })
        );
        engine.prepare(0);
        engine.items[0]
            .audio
            .as_mut()
            .unwrap()
            .as_mut()
            .unwrap()
            .panic_on_decode = true;
        if during_seek {
            engine.seek(500);
        }
        assert_eq!(engine.fill(&mut [0.0; 512]), 512);
        assert!(
            matches!(engine.pop_event(), Some(PlayerEvent::Failed { id: 1, generation: 7, reason }) if reason.contains("injected decoder panic"))
        );
        assert_eq!(
            engine.pop_event(),
            Some(PlayerEvent::Started {
                id: 2,
                generation: 7
            })
        );
        assert!(engine.pop_event().is_none());
        assert_eq!(engine.id(), Some(2));
        assert!(engine.fill(&mut [0.0; 512]) > 0);
    }
}

#[test]
fn an_items_gain_scales_its_samples() {
    let samples = |gain: f32| {
        let item = Item {
            id: 1,
            track: TrackId(OpId::new(DeviceId(1), 1)),
            path: PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../import-export/tests/fixtures/sine.flac"),
            title: String::new(),
            artist: String::new(),
            album: None,
            cover: None,
            duration_ms: Some(1000),
            gain,
        };
        let mut engine = Engine::new(48_000, 2);
        engine.set_window(Window {
            seq: 1,
            generation: 1,
            items: vec![item],
            current: 0,
            if_playing: None,
        });
        let mut out = [0.0; 512];
        assert_eq!(engine.fill(&mut out), 512);
        out
    };
    let full = samples(1.0);
    assert!(full.iter().any(|sample| sample.abs() > 0.01));
    for (half, full) in samples(0.5).iter().zip(full) {
        assert_eq!(*half, full * 0.5);
    }
}
