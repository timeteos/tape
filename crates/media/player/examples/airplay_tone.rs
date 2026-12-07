//! Plays a file to one AirPlay speaker through the player, to check pause,
//! resume, seek and volume by ear or with a microphone:
//! `airplay_tone <ip:port> <file> [--volume 0.25]`.
//!
//! Play 3 s, pause 2 s, play 3 s, seek to 20 s for 2 s, halve the volume for
//! 2 s, stop. Each step prints the milliseconds since the start and the position.
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};
use tape_core::ops::{DeviceId, OpId, TrackId};
use tape_player::{
    DesktopPlayer, Item, Player, Window,
    desktop::{OutputSelection, Speaker, SpeakerId},
};

fn main() -> Result<(), String> {
    let mut volume = 0.25f32;
    let mut positional = Vec::new();
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--volume" {
            volume = args
                .next()
                .and_then(|v| v.parse().ok())
                .ok_or("bad --volume")?;
        } else {
            positional.push(arg);
        }
    }
    let [address, file] = positional.as_slice() else {
        return Err("usage: airplay_tone <ip:port> <file> [--volume 0.25]".into());
    };
    if !(0.0..=0.3).contains(&volume) {
        return Err("a test is never louder than --volume 0.3".into());
    }
    let speaker = Speaker {
        id: SpeakerId("probe".into()),
        name: address.clone(),
        address: address.parse().map_err(|e| format!("{address}: {e}"))?,
    };
    let outputs = OutputSelection::default();
    outputs.set_volume(&speaker.id, volume);
    outputs.toggle(speaker.clone());
    let (events, _received) = tokio::sync::mpsc::unbounded_channel();
    let mut player = DesktopPlayer::new(events, &outputs)?;
    let start = Instant::now();
    let step = |player: &DesktopPlayer, name: &str| {
        println!(
            "{name} {} pos {}",
            start.elapsed().as_millis(),
            player.position_ms()
        );
    };
    let wait = |seconds| std::thread::sleep(Duration::from_secs(seconds));
    step(&player, "OPEN");
    player.set_window(Window {
        seq: 1,
        generation: 1,
        items: vec![Item {
            id: 1,
            track: TrackId(OpId::new(DeviceId(1), 1)),
            path: PathBuf::from(file),
            title: String::new(),
            artist: String::new(),
            album: None,
            cover: None,
            duration_ms: Some(40_000),
            gain: 1.0,
        }],
        current: 0,
        if_playing: None,
    });
    player.play();
    step(&player, "PLAY");
    wait(3);
    player.pause();
    step(&player, "PAUSE");
    wait(2);
    player.play();
    step(&player, "PLAY");
    wait(3);
    player.seek(20_000);
    step(&player, "SEEK");
    wait(2);
    outputs.set_volume(&speaker.id, volume / 2.0);
    step(&player, "VOLUME");
    wait(2);
    player.stop();
    step(&player, "STOP");
    Ok(())
}
