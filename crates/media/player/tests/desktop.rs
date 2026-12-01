#![cfg(feature = "desktop")]

use std::path::PathBuf;
use tape_core::ops::{DeviceId, OpId, TrackId};
use tape_player::{
    DesktopPlayer, Item, Player, PlayerEvent, Window,
    desktop::{Engine, OutputSelection},
};

fn item(n: u32, file: &str) -> Item {
    Item {
        id: u64::from(n),
        track: TrackId(OpId::new(DeviceId(1), n)),
        path: PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../import-export/tests/fixtures")
            .join(file),
        title: file.into(),
        artist: String::new(),
        album: None,
        cover: None,
        duration_ms: Some(1000),
    }
}
fn set_window(engine: &mut Engine, window: Window) {
    let seq = window.seq;
    engine.set_window(window);
    assert!(
        matches!(engine.pop_event(), Some(PlayerEvent::Window { seq: received, .. }) if received == seq)
    );
}

fn drain(engine: &mut Engine) -> (Vec<f32>, Vec<PlayerEvent>, Vec<usize>) {
    let mut samples = Vec::new();
    let mut events = Vec::new();
    let mut boundaries = Vec::new();
    let mut buffer = vec![0.0; 512];
    loop {
        let count = engine.fill(&mut buffer);
        while let Some(event) = engine.pop_event() {
            if matches!(event, PlayerEvent::Started { .. }) {
                boundaries.push(samples.len() / 2);
            }
            events.push(event);
        }
        samples.extend_from_slice(&buffer[..count]);
        if count == 0 {
            break;
        }
    }
    (samples, events, boundaries)
}
#[test]
fn formats_and_rates() {
    for file in [
        "sine.flac",
        "sine.mp3",
        "sine.m4a",
        "sine-faststart.m4a",
        "sine-alac.m4a",
        "sine.wav",
    ] {
        let mut engine = Engine::new(48_000, 2);
        set_window(
            &mut engine,
            Window {
                seq: 1,
                generation: 1,
                items: vec![item(1, file)],
                current: 0,
                if_playing: None,
            },
        );
        let (samples, events, _) = drain(&mut engine);
        assert!(
            (45_600..50_400).contains(&(samples.len() / 2)),
            "{file}: {} frames, {events:?}",
            samples.len() / 2
        );
        assert!(samples.iter().any(|s| s.abs() > 0.01), "{file}: silent");
        assert!(
            samples.as_chunks::<2>().0.iter().all(|s| s[0] == s[1]),
            "mono must map to both channels"
        );
        assert!(
            !events
                .iter()
                .any(|e| matches!(e, PlayerEvent::Failed { .. })),
            "{events:?}"
        );
        // Both directions must reset packet, decoder and filter state.
        for ms in [500, 100] {
            engine.seek(ms);
            assert!(
                engine.position_ms().abs_diff(ms) <= 1,
                "{file}: inaccurate seek"
            );
            let mut after_seek = [0.0; 9600];
            assert_eq!(
                engine.fill(&mut after_seek),
                after_seek.len(),
                "{file}: seek failed"
            );
            assert!(
                after_seek.iter().any(|s| s.abs() > 0.01),
                "{file}: silent seek"
            );
            assert!(engine.buffered_samples() < 48_000 * 4);
            assert!(
                !matches!(engine.pop_event(), Some(PlayerEvent::Failed { .. })),
                "{file}: failed after seek"
            );
        }
    }
}
#[test]
fn mp3_decodes_an_empty_channel_at_the_end_of_main_data() {
    // MPEG-1 Layer III stereo at 320 kbps. The first three channel/granule
    // lengths exhaust the main data (4092 + 3300 + 672 bits), and the last
    // channel has zero bits. Its offset is exactly at the end of the data.
    let mut frame = [0xff; 1044];
    frame[..36].copy_from_slice(&[
        0xff, 0xfb, 0xe0, 0x40, 0x00, 0x00, 0x0f, 0xfc, 0x00, 0x4b, 0x80, 0x00, 0x00, 0x09, 0x9c,
        0x80, 0x09, 0x70, 0x00, 0x00, 0x01, 0x0a, 0x80, 0x01, 0x2e, 0x00, 0x00, 0x00, 0x20, 0x00,
        0x00, 0x25, 0xc0, 0x00, 0x00, 0x04,
    ]);
    let directory = tempfile::tempdir().unwrap();
    let mut track = item(1, "empty-channel.mp3");
    track.path = directory.path().join("empty-channel.mp3");
    std::fs::write(&track.path, frame.repeat(3)).unwrap();

    let mut engine = Engine::new(44_100, 2);
    set_window(
        &mut engine,
        Window {
            seq: 1,
            generation: 1,
            items: vec![track],
            current: 0,
            if_playing: None,
        },
    );
    let (samples, events, _) = drain(&mut engine);
    assert_eq!(samples.len(), 3 * 1152 * 2, "{events:?}");
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, PlayerEvent::Failed { .. }))
    );
}

#[test]
fn continuous_window() {
    let items = ["sine.flac", "sine.mp3", "sine.m4a", "sine.wav"]
        .iter()
        .enumerate()
        .map(|(i, f)| item(i as u32, f))
        .collect::<Vec<_>>();
    let expected: Vec<_> = items.iter().map(|i| i.id).collect();
    let mut engine = Engine::new(48_000, 2);
    set_window(
        &mut engine,
        Window {
            seq: 1,
            generation: 1,
            items,
            current: 0,
            if_playing: None,
        },
    );
    let (samples, events, boundaries) = drain(&mut engine);
    assert!((188_000..196_000).contains(&(samples.len() / 2)));
    let started: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            PlayerEvent::Started { id, generation } => {
                assert_eq!(*generation, 1);
                Some(*id)
            }
            _ => None,
        })
        .collect();
    assert_eq!(started, expected);
    assert_eq!(
        events.last(),
        Some(&PlayerEvent::Ended {
            id: 3,
            generation: 1
        })
    );
    for frame in boundaries {
        // Allow up to 30 ms of codec priming or the sine's first zero crossing.
        assert!(samples[frame * 2..][..2880].iter().any(|v| v.abs() > 0.001));
    }
    assert!(engine.position_ms() >= 990);
}
#[test]
fn window_replacement_and_seek() {
    let mut engine = Engine::new(48_000, 2);
    let a = item(1, "sine.flac");
    let b = item(2, "sine.mp3");
    set_window(
        &mut engine,
        Window {
            seq: 1,
            generation: 1,
            items: vec![a.clone()],
            current: 0,
            if_playing: None,
        },
    );
    engine.fill(&mut [0.0; 9600]);
    assert_eq!(engine.position_ms(), 100);
    set_window(
        &mut engine,
        Window {
            seq: 1,
            generation: 1,
            items: vec![b.clone(), a.clone(), item(4, "sine.flac")],
            current: 1,
            if_playing: None,
        },
    );
    assert_eq!(engine.position_ms(), 100);
    engine.fill(&mut [0.0; 960]);
    assert!(engine.pop_event().is_none());
    set_window(
        &mut engine,
        Window {
            seq: 1,
            generation: 1,
            items: vec![b],
            current: 0,
            if_playing: None,
        },
    );
    assert_eq!(engine.position_ms(), 0);
    engine.seek(500);
    assert_eq!(engine.position_ms(), 500);
    let (samples, _, _) = drain(&mut engine);
    assert!((23_000..25_000).contains(&(samples.len() / 2)));
}
#[test]
fn failures_and_repeat() {
    let repeated = item(3, "sine.flac");
    let mut engine = Engine::new(48_000, 2);
    set_window(
        &mut engine,
        Window {
            seq: 1,
            generation: 1,
            items: vec![
                item(1, "missing.flac"),
                // Opus: symphonia has no decoder for it, whatever features the
                // workspace turns on (Vorbis may decode).
                item(2, "sine.opus"),
                item(4, "sine.opus"),
                repeated.clone(),
                Item {
                    id: 5,
                    ..repeated.clone()
                },
            ],
            current: 0,
            if_playing: None,
        },
    );
    let (samples, events, _) = drain(&mut engine);
    assert!((95_000..97_000).contains(&(samples.len() / 2)));
    assert_eq!(
        events
            .iter()
            .filter(|e| matches!(e, PlayerEvent::Failed { .. }))
            .count(),
        3
    );
    assert_eq!(
        events
            .iter()
            .filter(|e| matches!(
                e,
                PlayerEvent::Started {
                    id: 3 | 5,
                    generation: 1
                }
            ))
            .count(),
        2
    );
}
#[test]
#[ignore = "requires a working default output device"]
fn real_output() {
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let mut player =
        DesktopPlayer::new(tx, &OutputSelection::default()).expect("default output device");
    player.set_window(Window {
        seq: 1,
        generation: 1,
        items: vec![item(1, "sine.flac"), item(2, "sine.mp3")],
        current: 0,
        if_playing: None,
    });
    player.play();
    std::thread::sleep(std::time::Duration::from_secs(4));
    let mut starts = 0;
    let mut stopped = false;
    while let Ok(event) = rx.try_recv() {
        starts += usize::from(matches!(event, PlayerEvent::Started { .. }));
        stopped |= event
            == PlayerEvent::Ended {
                id: 2,
                generation: 1,
            };
    }
    assert_eq!(starts, 2);
    assert!(stopped);
}

#[test]
fn occurrence_identity_and_conditional_refill() {
    let a = item(1, "sine.flac");
    let b = Item { id: 2, ..a.clone() };
    let c = item(3, "sine.wav");
    let mut engine = Engine::new(48_000, 2);
    set_window(
        &mut engine,
        Window {
            seq: 1,
            generation: 1,
            items: vec![a.clone(), b.clone()],
            current: 0,
            if_playing: None,
        },
    );
    engine.fill(&mut [0.0; 9600]);
    engine.pop_event();
    set_window(
        &mut engine,
        Window {
            seq: 1,
            generation: 1,
            items: vec![a.clone(), c.clone()],
            current: 0,
            if_playing: Some(1),
        },
    );
    assert_eq!(engine.position_ms(), 100);
    set_window(
        &mut engine,
        Window {
            seq: 1,
            generation: 1,
            items: vec![b.clone()],
            current: 0,
            if_playing: None,
        },
    );
    assert_eq!(
        engine.position_ms(),
        0,
        "same track with another id restarts"
    );
    engine.fill(&mut [0.0; 960]);
    assert_eq!(
        engine.pop_event(),
        Some(PlayerEvent::Started {
            id: 2,
            generation: 1
        })
    );
    set_window(
        &mut engine,
        Window {
            seq: 1,
            generation: 1,
            items: vec![a, c],
            current: 0,
            if_playing: Some(1),
        },
    );
    assert_eq!(engine.position_ms(), 10, "stale refill must be dropped");
    let (_, events, _) = drain(&mut engine);
    assert_eq!(
        events.last(),
        Some(&PlayerEvent::Ended {
            id: 2,
            generation: 1
        })
    );
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, PlayerEvent::Started { .. }))
    );
}

#[test]
fn events_use_the_latest_applied_generation() {
    let mut engine = Engine::new(48_000, 2);
    set_window(
        &mut engine,
        Window {
            seq: 1,
            generation: 10,
            items: vec![item(1, "sine.flac"), item(2, "missing.flac")],
            current: 0,
            if_playing: None,
        },
    );
    engine.fill(&mut [0.0; 960]);
    assert_eq!(
        engine.pop_event(),
        Some(PlayerEvent::Started {
            id: 1,
            generation: 10
        })
    );
    set_window(
        &mut engine,
        Window {
            seq: 1,
            generation: 11,
            items: vec![
                item(1, "sine.flac"),
                item(3, "missing.flac"),
                item(4, "sine.wav"),
            ],
            current: 0,
            if_playing: Some(1),
        },
    );
    set_window(
        &mut engine,
        Window {
            seq: 1,
            generation: 12,
            items: vec![],
            current: 0,
            if_playing: Some(999),
        },
    );
    let (_, events, _) = drain(&mut engine);
    assert!(matches!(
        &events[0],
        PlayerEvent::Failed {
            id: 3,
            generation: 11,
            ..
        }
    ));
    assert_eq!(
        events[1],
        PlayerEvent::Started {
            id: 4,
            generation: 11
        }
    );
    assert_eq!(
        events[2],
        PlayerEvent::Ended {
            id: 4,
            generation: 11
        }
    );
}

#[test]
fn long_wav_streams_with_bounded_buffers_and_file_seeks() {
    use std::{
        fs::File,
        io::{BufWriter, Write},
        time::{Duration, Instant},
    };

    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("long.wav");
    let mut wav = BufWriter::new(File::create(&path).unwrap());
    let source_rate = 8000u32;
    let seconds = 600u32;
    let data_bytes = source_rate * seconds * 2;
    wav.write_all(b"RIFF").unwrap();
    wav.write_all(&(data_bytes + 36).to_le_bytes()).unwrap();
    wav.write_all(b"WAVEfmt ").unwrap();
    wav.write_all(&16u32.to_le_bytes()).unwrap();
    wav.write_all(&1u16.to_le_bytes()).unwrap(); // PCM.
    wav.write_all(&1u16.to_le_bytes()).unwrap(); // Mono.
    wav.write_all(&source_rate.to_le_bytes()).unwrap();
    wav.write_all(&(source_rate * 2).to_le_bytes()).unwrap();
    wav.write_all(&2u16.to_le_bytes()).unwrap();
    wav.write_all(&16u16.to_le_bytes()).unwrap();
    wav.write_all(b"data").unwrap();
    wav.write_all(&data_bytes.to_le_bytes()).unwrap();
    for second in 0..seconds {
        // Each second has a distinct value to detect incorrect seeks.
        let sample = ((second + 1) as i16 * 40).to_le_bytes();
        let block = sample.repeat(source_rate as usize);
        wav.write_all(&block).unwrap();
    }
    wav.flush().unwrap();
    drop(wav);
    let mut current = item(1, "unused.wav");
    current.path = path;
    current.duration_ms = Some(u64::from(seconds) * 1000);
    let mut next = current.clone();
    next.id = 2;
    let mut engine = Engine::new(48_000, 2);
    set_window(
        &mut engine,
        Window {
            seq: 1,
            generation: 1,
            items: vec![current.clone(), next],
            current: 0,
            if_playing: None,
        },
    );
    let mut output = [0.0; 9600];
    let limit = 2 * 48_000 * 2;
    for _ in 0..1200 {
        assert_eq!(engine.fill(&mut output), output.len());
        assert!(
            engine.buffered_samples() < limit,
            "decoded audio must stay below two seconds"
        );
    }
    assert_eq!(engine.position_ms(), 120_000);
    for (ms, expected) in [
        (540_000, 541.0 * 40.0 / 32768.0),
        (10_000, 11.0 * 40.0 / 32768.0),
    ] {
        let began = Instant::now();
        engine.seek(ms);
        assert!(
            began.elapsed() < Duration::from_secs(1),
            "a seek must not decode the preceding minutes"
        );
        assert!(engine.position_ms().abs_diff(ms) <= 1);
        assert!(engine.buffered_samples() < limit);
        assert_eq!(engine.fill(&mut output), output.len());
        assert!(engine.buffered_samples() < limit);
        assert!(
            (output[output.len() - 1] - expected).abs() < 0.002,
            "seek landed on the wrong second"
        );
    }
    // The played entry becomes previous and releases its buffers.
    let other = item(3, "sine.flac");
    set_window(
        &mut engine,
        Window {
            seq: 1,
            generation: 2,
            items: vec![current.clone(), other],
            current: 1,
            if_playing: None,
        },
    );
    assert_eq!(engine.buffered_samples(), 0);
    set_window(
        &mut engine,
        Window {
            seq: 1,
            generation: 3,
            items: vec![current],
            current: 0,
            if_playing: None,
        },
    );
    assert_eq!(engine.position_ms(), 0);
    assert_eq!(engine.fill(&mut output), output.len());
    assert!((output[output.len() - 1] - 40.0 / 32768.0).abs() < 0.002);
}

fn write_wav(path: &std::path::Path, rate: u32, samples: &[i16]) {
    use std::io::Write;
    let mut file = std::io::BufWriter::new(std::fs::File::create(path).unwrap());
    let size = samples.len() as u32 * 2;
    file.write_all(b"RIFF").unwrap();
    file.write_all(&(36 + size).to_le_bytes()).unwrap();
    file.write_all(b"WAVEfmt ").unwrap();
    file.write_all(&16u32.to_le_bytes()).unwrap();
    file.write_all(&1u16.to_le_bytes()).unwrap();
    file.write_all(&1u16.to_le_bytes()).unwrap();
    file.write_all(&rate.to_le_bytes()).unwrap();
    file.write_all(&(rate * 2).to_le_bytes()).unwrap();
    file.write_all(&2u16.to_le_bytes()).unwrap();
    file.write_all(&16u16.to_le_bytes()).unwrap();
    file.write_all(b"data").unwrap();
    file.write_all(&size.to_le_bytes()).unwrap();
    for sample in samples {
        file.write_all(&sample.to_le_bytes()).unwrap();
    }
    file.flush().unwrap();
}

#[test]
fn wav_joins_are_sample_exact() {
    let directory = tempfile::tempdir().unwrap();
    let samples: Vec<i16> = (0..23_010)
        .map(|i| (i * 17 % 30_001 - 15_000) as i16)
        .collect();
    let paths = [
        directory.path().join("a.wav"),
        directory.path().join("b.wav"),
    ];
    write_wav(&paths[0], 48_000, &samples[..10_003]);
    write_wav(&paths[1], 48_000, &samples[10_003..]);
    let items = paths
        .into_iter()
        .enumerate()
        .map(|(i, path)| Item {
            path,
            ..item(i as u32, "unused")
        })
        .collect();
    let mut engine = Engine::new(48_000, 2);
    set_window(
        &mut engine,
        Window {
            seq: 1,
            items,
            current: 0,
            if_playing: None,
            generation: 1,
        },
    );
    let (actual, events, boundaries) = drain(&mut engine);
    let expected: Vec<f32> = samples
        .iter()
        .flat_map(|v| [f32::from(*v) / 32768.0; 2])
        .collect();
    assert_eq!(
        actual, expected,
        "join must not insert, duplicate, or drop samples"
    );
    assert_eq!(boundaries, [0, 10_003]);
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, PlayerEvent::Failed { .. }))
    );
}

#[test]
fn resampled_wav_joins_have_exact_lengths_and_no_silent_gap() {
    let directory = tempfile::tempdir().unwrap();
    for rate in [44_100u32, 8_000] {
        let counts = [4_411usize, 7_891];
        let mut items = Vec::new();
        for (i, count) in counts.into_iter().enumerate() {
            let path = directory.path().join(format!("{rate}-{i}.wav"));
            let samples: Vec<i16> = (0..count).map(|n| (2000 + n % 10000) as i16).collect();
            write_wav(&path, rate, &samples);
            items.push(Item {
                path,
                ..item(i as u32, "unused")
            });
        }
        let mut engine = Engine::new(48_000, 2);
        set_window(
            &mut engine,
            Window {
                seq: 1,
                items,
                current: 0,
                if_playing: None,
                generation: 1,
            },
        );
        let (samples, _, boundaries) = drain(&mut engine);
        let expected =
            counts.map(|count| (count as f64 * 48_000.0 / f64::from(rate)).round() as usize);
        assert_eq!(boundaries, [0, expected[0]]);
        assert_eq!(samples.len() / 2, expected.iter().sum::<usize>());
        let total =
            (counts.iter().sum::<usize>() as f64 * 48_000.0 / f64::from(rate)).round() as usize;
        assert!((samples.len() / 2).abs_diff(total) <= 2);
        let join = boundaries[1] * 2;
        for window in samples[join - 256..join + 256].windows(16) {
            assert!(
                window.iter().any(|v| v.abs() > 0.001),
                "resampling inserted silence at the join"
            );
        }
    }
}

#[test]
fn wav_seek_starts_at_the_requested_sample() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("seek.wav");
    let samples: Vec<i16> = (0..96_000)
        .map(|i| (i * 17 % 30_001 - 15_000) as i16)
        .collect();
    write_wav(&path, 48_000, &samples);
    let mut engine = Engine::new(48_000, 2);
    set_window(
        &mut engine,
        Window {
            seq: 1,
            items: vec![Item {
                path,
                ..item(1, "unused")
            }],
            current: 0,
            if_playing: None,
            generation: 1,
        },
    );
    for ms in (0..2000).step_by(7).chain((0..2000).rev().step_by(9)) {
        engine.seek(ms);
        assert_eq!(engine.position_ms(), ms);
        let mut output = [0.0; 2];
        assert_eq!(engine.fill(&mut output), 2);
        assert_eq!(
            output,
            [f32::from(samples[ms as usize * 48]) / 32768.0; 2],
            "seek to {ms} ms"
        );
    }
}

#[test]
fn explicit_window_is_acknowledged_before_its_audio_events() {
    for file in ["sine.flac", "missing.flac"] {
        let mut engine = Engine::new(48_000, 2);
        engine.set_window(Window {
            seq: 40,
            generation: 11,
            items: vec![item(1, file)],
            current: 0,
            if_playing: None,
        });
        engine.fill(&mut [0.0; 512]);
        assert_eq!(
            engine.pop_event(),
            Some(PlayerEvent::Window {
                seq: 40,
                applied: true
            })
        );
        let event = engine.pop_event();
        if file == "sine.flac" {
            assert_eq!(
                event,
                Some(PlayerEvent::Started {
                    id: 1,
                    generation: 11
                })
            );
        } else {
            assert!(matches!(
                event,
                Some(PlayerEvent::Failed {
                    id: 1,
                    generation: 11,
                    ..
                })
            ));
            assert_eq!(
                engine.pop_event(),
                Some(PlayerEvent::Ended {
                    id: 1,
                    generation: 11
                })
            );
        }
        assert!(engine.pop_event().is_none());
    }
}

#[test]
fn rejected_refill_is_acknowledged_without_changing_playback() {
    let mut engine = Engine::new(48_000, 2);
    engine.set_window(Window {
        seq: 41,
        generation: 11,
        items: vec![item(1, "sine.wav"), item(2, "sine.flac")],
        current: 0,
        if_playing: None,
    });
    assert_eq!(
        engine.pop_event(),
        Some(PlayerEvent::Window {
            seq: 41,
            applied: true
        })
    );
    assert_eq!(engine.fill(&mut vec![0.0; 96_000]), 96_000);
    assert_eq!(
        engine.pop_event(),
        Some(PlayerEvent::Started {
            id: 1,
            generation: 11
        })
    );
    assert_eq!(engine.fill(&mut [0.0; 960]), 960);
    assert_eq!(
        engine.pop_event(),
        Some(PlayerEvent::Started {
            id: 2,
            generation: 11
        })
    );
    let position = engine.position_ms();
    let buffered = engine.buffered_samples();
    engine.set_window(Window {
        seq: 42,
        generation: 99,
        items: vec![item(1, "sine.wav"), item(3, "missing.flac")],
        current: 0,
        if_playing: Some(1),
    });
    assert_eq!(
        engine.pop_event(),
        Some(PlayerEvent::Window {
            seq: 42,
            applied: false
        })
    );
    assert!(engine.pop_event().is_none());
    assert_eq!(engine.position_ms(), position);
    assert_eq!(engine.buffered_samples(), buffered);
    let (_, events, _) = drain(&mut engine);
    assert_eq!(
        events,
        [PlayerEvent::Ended {
            id: 2,
            generation: 11
        }]
    );
}

#[test]
fn replacing_unheard_audio_keeps_each_window_acknowledgement() {
    let mut engine = Engine::new(48_000, 2);
    engine.set_window(Window {
        seq: 51,
        generation: 11,
        items: vec![item(1, "missing.flac")],
        current: 0,
        if_playing: None,
    });
    engine.set_window(Window {
        seq: 52,
        generation: 12,
        items: vec![item(2, "sine.flac")],
        current: 0,
        if_playing: None,
    });
    engine.fill(&mut [0.0; 512]);
    assert_eq!(
        engine.pop_event(),
        Some(PlayerEvent::Window {
            seq: 51,
            applied: true
        })
    );
    assert_eq!(
        engine.pop_event(),
        Some(PlayerEvent::Window {
            seq: 52,
            applied: true
        })
    );
    assert_eq!(
        engine.pop_event(),
        Some(PlayerEvent::Started {
            id: 2,
            generation: 12
        })
    );
    assert!(engine.pop_event().is_none());
}
