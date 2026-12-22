//! `Playback` against the simulated player, in virtual time.

use std::collections::HashMap;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};

use tape_core::ops::{DeviceId, OpId, TrackId};
use tape_player::{
    Command, Item, NewPlayer, Occurrence, Playback, PlaybackEvent, PlayerFactory, PlayerState,
    Repeat, SimHandle, SimPlayer, Tracks,
};
use tokio::sync::{broadcast, mpsc, watch};

fn t(n: u32) -> TrackId {
    TrackId(OpId::new(DeviceId(1), n))
}

fn tracks_of(occurrences: Vec<Occurrence>) -> Vec<TrackId> {
    occurrences.into_iter().map(|o| o.track).collect()
}

fn ts(range: std::ops::RangeInclusive<u32>) -> Vec<TrackId> {
    range.map(t).collect()
}

/// The files of this device: tests remove entries to make a file vanish.
struct Files {
    items: Mutex<HashMap<TrackId, Item>>,
    /// While closed, `item` waits: the test decides when a refill goes on.
    gate: watch::Sender<bool>,
}

impl Files {
    fn add(&self, n: u32, file: &str) {
        let item = Item {
            id: 0,
            track: t(n),
            path: PathBuf::from(format!("/music/{file}")),
            title: format!("Track {n}"),
            artist: "Artist".to_string(),
            album: None,
            cover: None,
            duration_ms: Some(1000),
            gain: 1.0,
        };
        self.items.lock().unwrap().insert(t(n), item);
    }

    fn remove(&self, n: u32) {
        self.items.lock().unwrap().remove(&t(n));
    }
}

impl Tracks for Files {
    fn item<'a>(
        &'a self,
        track: TrackId,
    ) -> Pin<Box<dyn std::future::Future<Output = Option<Item>> + Send + 'a>> {
        Box::pin(async move {
            let mut open = self.gate.subscribe();
            let _ = open.wait_for(|open| *open).await;
            self.items.lock().unwrap().get(&track).cloned()
        })
    }
}

struct TestPlayers {
    handles: Mutex<Vec<SimHandle>>,
    /// Set before the player exists: the next one made queues from the start.
    queueing: AtomicBool,
}

impl PlayerFactory for TestPlayers {
    fn create(&self) -> Result<NewPlayer, String> {
        let (sender, receiver) = mpsc::unbounded_channel();
        let (player, handle) = SimPlayer::new(sender);
        if self.queueing.load(Ordering::SeqCst) {
            handle.queue_commands(true);
        }
        self.handles.lock().unwrap().push(handle);
        Ok((Box::new(player), receiver))
    }
}

/// The test's hand on the latest player made. `queue_commands` before any
/// play applies to the player made next.
struct SimProxy {
    players: Arc<TestPlayers>,
}

impl SimProxy {
    fn handle(&self) -> SimHandle {
        self.players
            .handles
            .lock()
            .unwrap()
            .last()
            .cloned()
            .expect("a player was made")
    }

    fn advance(&self, ms: u64) {
        self.handle().advance(ms);
    }

    fn queue_commands(&self, queueing: bool) {
        self.players.queueing.store(queueing, Ordering::SeqCst);
        if let Some(handle) = self.players.handles.lock().unwrap().last().cloned() {
            handle.queue_commands(queueing);
        }
    }

    fn close_events(&self) {
        self.handle().close_events();
    }

    fn apply_queued(&self) {
        self.handle().apply_queued();
    }

    fn set_interrupted(&self, interrupted: bool) {
        self.handle().set_interrupted(interrupted);
    }

    fn press(&self, command: Command) {
        self.handle().press(command);
    }

    fn windows(&self) -> Vec<(Vec<TrackId>, usize)> {
        self.handle().windows()
    }

    fn dropped_windows(&self) -> usize {
        self.handle().dropped_windows()
    }

    fn items_given(&self) -> Vec<Item> {
        self.handle().items_given()
    }

    fn current(&self) -> Option<TrackId> {
        self.handle().current()
    }

    fn state(&self) -> PlayerState {
        self.handle().state()
    }

    fn position_ms(&self) -> u64 {
        self.handle().position_ms()
    }
}

struct Rig {
    playback: Playback,
    sim: SimProxy,
    files: Arc<Files>,
    events: broadcast::Receiver<PlaybackEvent>,
}

/// Tracks 1 to 30, 1 s each; tracks 21 and up are for the queue.
fn rig() -> Rig {
    let files = Arc::new(Files {
        items: Mutex::default(),
        gate: watch::channel(true).0,
    });
    for n in 1..=30 {
        files.add(n, &format!("{n}.mp3"));
    }
    let players = Arc::new(TestPlayers {
        handles: Mutex::default(),
        queueing: AtomicBool::new(false),
    });
    let playback = Playback::new(players.clone(), files.clone());
    let events = playback.events();
    Rig {
        playback,
        sim: SimProxy { players },
        files,
        events,
    }
}

impl Rig {
    /// Lets the event task run until it has nothing left to do.
    async fn settle(&self) {
        for _ in 0..50 {
            tokio::task::yield_now().await;
        }
    }

    async fn command(&self, command: Command) {
        self.playback.command(command).await;
        self.settle().await;
    }

    async fn advance(&self, ms: u64) {
        self.sim.advance(ms);
        self.settle().await;
    }

    fn track_events(&mut self) -> Vec<PlaybackEvent> {
        let mut all = Vec::new();
        while let Ok(event) = self.events.try_recv() {
            if !matches!(
                event,
                PlaybackEvent::Status(_) | PlaybackEvent::Interrupted(_)
            ) {
                all.push(event);
            }
        }
        all
    }

    async fn current(&self) -> Option<TrackId> {
        self.playback
            .tracklist(|tracklist| tracklist.current().map(|o| o.track))
            .await
    }

    fn last_window(&self) -> (Vec<TrackId>, usize) {
        self.sim.windows().last().cloned().expect("a window")
    }

    async fn play_list(&self, tracks: Vec<TrackId>, start: usize) {
        self.command(Command::PlayList {
            tracks,
            start,
            shuffle: None,
        })
        .await;
    }
}

#[tokio::test]
async fn play_list_gives_the_player_a_window_and_plays() {
    let mut rig = rig();
    rig.play_list(ts(1..=6), 0).await;

    // No previous at the start of the tape.
    assert_eq!(rig.last_window(), (ts(1..=3), 0));
    assert_eq!(rig.sim.state(), PlayerState::Playing);
    assert_eq!(rig.sim.current(), Some(t(1)));
    assert!(rig.track_events().contains(&PlaybackEvent::Started {
        track: t(1),
        duration_ms: Some(1000)
    }));
    let state = rig.playback.state().borrow().clone();
    assert_eq!(state.status, PlayerState::Playing);
    assert_eq!(state.current, Some(t(1)));

    // Clicking the third track of the list: the ones before are history.
    rig.play_list(ts(1..=6), 2).await;
    assert_eq!(rig.last_window(), (ts(2..=5), 1));
    assert_eq!(rig.playback.state().borrow().current, Some(t(3)));
}

#[tokio::test]
async fn time_passing_plays_the_list_to_its_end() {
    let mut rig = rig();
    rig.play_list(ts(1..=6), 0).await;
    rig.track_events();

    // Part of the way into track 2: the refill must not restart it.
    rig.advance(1200).await;
    assert_eq!(rig.current().await, Some(t(2)));
    assert_eq!(rig.last_window(), (ts(1..=4), 1));
    assert_eq!(rig.sim.position_ms(), 200);

    rig.advance(800).await;
    assert_eq!(rig.last_window(), (ts(2..=5), 1));
    rig.advance(1000).await;
    assert_eq!(rig.last_window(), (ts(3..=6), 1));
    rig.advance(1000).await;
    assert_eq!(rig.last_window(), (ts(4..=6), 1));
    rig.advance(1000).await;
    assert_eq!(rig.last_window(), (ts(5..=6), 1));
    assert_eq!(rig.current().await, Some(t(6)));

    rig.advance(1000).await;
    assert_eq!(rig.playback.state().borrow().status, PlayerState::Stopped);
    assert_eq!(rig.current().await, Some(t(6)));
    let started: Vec<_> = rig
        .track_events()
        .into_iter()
        .filter(|event| matches!(event, PlaybackEvent::Started { .. }))
        .collect();
    assert_eq!(
        started,
        (2..=6)
            .map(|n| PlaybackEvent::Started {
                track: t(n),
                duration_ms: Some(1000)
            })
            .collect::<Vec<_>>()
    );
}

#[tokio::test]
async fn next_pressed_quickly_and_previous() {
    let mut rig = rig();
    rig.play_list(ts(1..=10), 0).await;
    rig.track_events();
    for _ in 0..5 {
        rig.playback.command(Command::Next).await;
    }
    rig.settle().await;

    // The tracklist moved 5, and the late events did not move it back.
    assert_eq!(rig.current().await, Some(t(6)));
    assert_eq!(rig.last_window(), (ts(5..=8), 1));
    assert_eq!(rig.sim.current(), Some(t(6)));
    assert_eq!(rig.playback.state().borrow().current, Some(t(6)));
    let started: Vec<_> = rig
        .track_events()
        .into_iter()
        .filter(|event| matches!(event, PlaybackEvent::Started { .. }))
        .collect();
    assert_eq!(
        started,
        vec![PlaybackEvent::Started {
            track: t(6),
            duration_ms: Some(1000)
        }]
    );

    // Within 3 s: back to the previous track.
    rig.advance(1000).await; // now in track 7
    assert_eq!(rig.current().await, Some(t(7)));
    rig.advance(200).await;
    rig.command(Command::Previous).await;
    assert_eq!(rig.current().await, Some(t(6)));
    assert_eq!(rig.sim.current(), Some(t(6)));

    // At the start of the tape: the track restarts.
    rig.command(Command::Clear).await;
    rig.play_list(ts(1..=3), 0).await;
    rig.advance(500).await;
    rig.command(Command::Previous).await;
    assert_eq!(rig.current().await, Some(t(1)));
    assert_eq!(rig.sim.position_ms(), 0);
}

#[tokio::test]
async fn previous_after_3_seconds_restarts_the_track() {
    let rig = rig();
    rig.files
        .items
        .lock()
        .unwrap()
        .get_mut(&t(2))
        .unwrap()
        .duration_ms = Some(10_000);
    rig.play_list(ts(1..=4), 1).await;
    rig.advance(3000).await;
    rig.command(Command::Previous).await;
    // Exactly 3 s is not "more than": back to the previous track.
    assert_eq!(rig.current().await, Some(t(1)));

    rig.play_list(ts(1..=4), 1).await;
    rig.advance(3500).await;
    assert_eq!(rig.sim.position_ms(), 3500);
    rig.command(Command::Previous).await;
    assert_eq!(rig.current().await, Some(t(2)));
    assert_eq!(rig.sim.current(), Some(t(2)));
    assert_eq!(rig.sim.position_ms(), 0);
    assert_eq!(rig.sim.state(), PlayerState::Playing);
}

#[tokio::test]
async fn the_systems_commands_act_like_the_apps() {
    let rig = rig();
    rig.play_list(ts(1..=5), 0).await;

    rig.sim.press(Command::Next);
    rig.settle().await;
    assert_eq!(rig.current().await, Some(t(2)));
    assert_eq!(rig.sim.current(), Some(t(2)));

    rig.sim.press(Command::Toggle);
    rig.settle().await;
    assert_eq!(rig.sim.state(), PlayerState::Paused);
    assert_eq!(rig.playback.state().borrow().status, PlayerState::Paused);

    rig.sim.press(Command::Toggle);
    rig.settle().await;
    assert_eq!(rig.sim.state(), PlayerState::Playing);

    rig.sim.press(Command::Previous);
    rig.settle().await;
    assert_eq!(rig.current().await, Some(t(1)));
}

#[tokio::test]
async fn a_track_whose_file_is_gone_is_skipped() {
    let mut rig = rig();
    rig.files.remove(2);
    rig.play_list(ts(1..=5), 0).await;

    assert_eq!(rig.last_window(), (vec![t(1), t(3), t(4)], 0));
    assert!(rig.track_events().contains(&PlaybackEvent::Missing(t(2))));
    let entries = rig
        .playback
        .tracklist(|l| tracks_of(l.read(0..l.len())))
        .await;
    assert_eq!(entries, vec![t(1), t(3), t(4), t(5)]);

    // The clicked track itself is gone: the next one plays.
    rig.files.remove(10);
    rig.play_list(ts(10..=13), 0).await;
    assert_eq!(rig.current().await, Some(t(11)));
    assert_eq!(rig.sim.current(), Some(t(11)));
    assert!(rig.track_events().contains(&PlaybackEvent::Missing(t(10))));
    for (window, _) in rig.sim.windows() {
        assert!(!window.contains(&t(2)) && !window.contains(&t(10)));
    }

    // A file that vanishes after it was queued is found when it enters the
    // window.
    rig.play_list(ts(20..=25), 0).await;
    rig.track_events();
    rig.files.remove(23);
    rig.advance(1000).await;
    assert!(rig.track_events().contains(&PlaybackEvent::Missing(t(23))));
    assert_eq!(rig.last_window(), (vec![t(20), t(21), t(22), t(24)], 1));
}

#[tokio::test]
async fn a_broken_file_fails_and_the_next_plays() {
    let mut rig = rig();
    rig.files.add(2, "broken.mp3");
    rig.play_list(ts(1..=5), 0).await;
    rig.track_events();

    rig.advance(1000).await;
    let events = rig.track_events();
    assert!(events.contains(&PlaybackEvent::Failed {
        track: t(2),
        reason: "simulated: broken file".to_string()
    }));
    assert!(events.contains(&PlaybackEvent::Started {
        track: t(3),
        duration_ms: Some(1000)
    }));
    assert_eq!(rig.sim.current(), Some(t(3)));
    assert_eq!(rig.current().await, Some(t(3)));
    assert_eq!(rig.last_window(), (ts(2..=5), 1));
}

#[tokio::test]
async fn catching_up_after_several_tracks_ended() {
    let rig = rig();
    rig.play_list(ts(1..=10), 0).await;

    // Tracks 2 and 3 start while the task has no time to run.
    rig.sim.advance(2500);
    rig.settle().await;
    assert_eq!(rig.sim.current(), Some(t(3)));
    assert_eq!(rig.current().await, Some(t(3)));
    assert_eq!(rig.last_window(), (ts(2..=5), 1));
    assert_eq!(rig.playback.state().borrow().status, PlayerState::Playing);

    // Further than the window goes: the player stops on its last item, the
    // tracklist follows it there, and plays on from the next track.
    rig.sim.advance(10_000);
    rig.settle().await;
    assert_eq!(rig.current().await, rig.sim.current());
    assert_eq!(rig.current().await, Some(t(6)));
    assert_eq!(rig.sim.state(), PlayerState::Playing);
    assert_eq!(rig.playback.state().borrow().status, PlayerState::Playing);
}

#[tokio::test]
async fn repeat_one_and_repeat_all() {
    let mut rig = rig();
    rig.play_list(ts(1..=3), 0).await;
    rig.command(Command::SetRepeat(Repeat::One)).await;
    assert_eq!(rig.last_window(), (vec![t(1), t(1), t(1)], 0));
    rig.track_events();

    for _ in 0..4 {
        rig.advance(1000).await;
    }
    let again = rig
        .track_events()
        .into_iter()
        .filter(|event| {
            *event
                == PlaybackEvent::Started {
                    track: t(1),
                    duration_ms: Some(1000),
                }
        })
        .count();
    assert_eq!(again, 4);
    assert_eq!(rig.current().await, Some(t(1)));
    assert_eq!(rig.sim.state(), PlayerState::Playing);

    // Next still moves on.
    rig.command(Command::Next).await;
    assert_eq!(rig.current().await, Some(t(2)));
    assert_eq!(rig.last_window(), (vec![t(1), t(2), t(2), t(2)], 1));

    rig.command(Command::SetRepeat(Repeat::All)).await;
    rig.track_events();
    for _ in 0..2 {
        rig.advance(1000).await;
    }
    // 2 -> 3 -> back to the start of the list.
    assert_eq!(rig.current().await, Some(t(1)));
    assert_eq!(rig.sim.state(), PlayerState::Playing);
    assert!(rig.track_events().contains(&PlaybackEvent::Started {
        track: t(1),
        duration_ms: Some(1000)
    }));
}

#[tokio::test]
async fn edits_ahead_do_not_interrupt_the_current_track() {
    let mut rig = rig();
    rig.play_list(ts(1..=10), 0).await;
    rig.advance(500).await;
    rig.track_events();

    rig.command(Command::Move {
        from: 1,
        to: 2,
        queued: false,
    })
    .await;
    assert_eq!(rig.last_window(), (vec![t(1), t(3), t(2)], 0));
    rig.command(Command::PlayNext(vec![t(21)])).await;
    assert_eq!(rig.last_window(), (vec![t(1), t(21), t(3)], 0));
    rig.command(Command::AddToQueue(vec![t(22)])).await;
    assert_eq!(rig.last_window(), (vec![t(1), t(21), t(22)], 0));
    rig.command(Command::Move {
        from: 1,
        to: 2,
        queued: true,
    })
    .await;
    assert_eq!(rig.last_window(), (vec![t(1), t(22), t(21)], 0));
    rig.command(Command::Remove(1)).await;
    assert_eq!(rig.last_window(), (vec![t(1), t(21), t(3)], 0));
    rig.command(Command::ClearQueue).await;
    assert_eq!(rig.last_window(), (vec![t(1), t(3), t(2)], 0));

    assert_eq!(rig.sim.current(), Some(t(1)));
    assert_eq!(rig.sim.position_ms(), 500);
    assert_eq!(rig.sim.state(), PlayerState::Playing);
    assert!(rig.track_events().is_empty());
}

#[tokio::test]
async fn stop_then_play_starts_over_and_clear_keeps_the_current_track() {
    let rig = rig();
    rig.play_list(ts(1..=5), 0).await;
    rig.advance(1500).await;
    assert_eq!(rig.current().await, Some(t(2)));

    rig.command(Command::Stop).await;
    assert_eq!(rig.sim.state(), PlayerState::Stopped);
    assert_eq!(rig.sim.current(), None);
    assert_eq!(rig.playback.state().borrow().status, PlayerState::Stopped);
    assert_eq!(rig.current().await, Some(t(2)));

    rig.command(Command::Play).await;
    assert_eq!(rig.sim.state(), PlayerState::Playing);
    assert_eq!(rig.sim.current(), Some(t(2)));
    assert_eq!(rig.sim.position_ms(), 0);
    assert_eq!(rig.last_window(), (ts(1..=4), 1));

    rig.command(Command::Clear).await;
    assert_eq!(rig.sim.state(), PlayerState::Playing);
    assert_eq!(rig.sim.current(), Some(t(2)));
    assert_eq!(
        rig.playback
            .tracklist(|l| tracks_of(l.read(0..l.len())))
            .await,
        ts(1..=2)
    );
    assert!(rig.playback.tracklist(|l| l.upcoming(1).is_empty()).await);
}

#[tokio::test]
async fn next_at_the_end_stops_and_play_replays_the_last() {
    let rig = rig();
    rig.play_list(ts(1..=2), 1).await;
    rig.command(Command::Next).await;
    assert_eq!(rig.sim.state(), PlayerState::Stopped);
    assert_eq!(rig.current().await, Some(t(2)));
    rig.command(Command::Play).await;
    assert_eq!(rig.sim.current(), Some(t(2)));
    assert_eq!(rig.sim.state(), PlayerState::Playing);
}

#[tokio::test]
async fn only_what_the_app_gave_is_played() {
    let rig = rig();
    let before = rig.files.items.lock().unwrap().clone();
    rig.files.remove(4);
    rig.files.add(7, "broken.mp3");
    rig.play_list(ts(1..=10), 0).await;
    rig.command(Command::AddToQueue(vec![t(22), t(4)])).await;
    for _ in 0..4 {
        rig.advance(1000).await;
    }
    rig.command(Command::Next).await;
    rig.command(Command::Previous).await;

    let given = rig.sim.items_given();
    assert!(!given.is_empty());
    let now = rig.files.items.lock().unwrap().clone();
    for item in given {
        assert!(item.track != t(4), "a missing track reached the player");
        let known = now.get(&item.track).or(before.get(&item.track));
        assert_eq!(known, Some(&Item { id: 0, ..item }));
    }
}

#[tokio::test]
async fn a_started_event_of_a_stopped_window_does_not_stay_expected() {
    let mut rig = rig();
    rig.play_list(ts(1..=3), 0).await;
    rig.command(Command::SetRepeat(Repeat::All)).await;

    // The track is played, then stopped, before the task sees anything.
    rig.playback.command(Command::PlayTrack(t(2))).await;
    rig.playback.command(Command::Stop).await;
    rig.settle().await;
    rig.command(Command::Play).await;
    assert_eq!(rig.current().await, Some(t(2)));
    rig.track_events();

    // 2 -> 2 -> 3 -> 1 -> 2, all by itself: the tracklist follows.
    for _ in 0..4 {
        rig.advance(1000).await;
    }
    assert_eq!(rig.sim.current(), Some(t(2)));
    assert_eq!(rig.current().await, Some(t(2)));
    let started = rig.track_events();
    assert!(started.contains(&PlaybackEvent::Started {
        track: t(1),
        duration_ms: Some(1000)
    }));
    assert!(started.contains(&PlaybackEvent::Started {
        track: t(2),
        duration_ms: Some(1000)
    }));
}

#[tokio::test]
async fn an_explicit_play_of_the_playing_track_starts_it_over() {
    let rig = rig();
    rig.play_list(ts(1..=5), 0).await;
    rig.advance(1500).await;
    assert_eq!(rig.sim.position_ms(), 500);

    rig.play_list(ts(1..=5), 1).await;
    assert_eq!(rig.current().await, Some(t(2)));
    assert_eq!(rig.sim.position_ms(), 0);

    rig.advance(400).await;
    rig.command(Command::PlayTrack(t(2))).await;
    assert_eq!(rig.sim.position_ms(), 0);
    assert_eq!(rig.sim.state(), PlayerState::Playing);

    rig.advance(400).await;
    let head = rig.playback.tracklist(|l| l.head().unwrap()).await;
    rig.command(Command::Jump {
        position: head,
        play: true,
    })
    .await;
    assert_eq!(rig.sim.position_ms(), 0);

    // Next does not restart: it moves.
    rig.advance(400).await;
    rig.command(Command::Next).await;
    assert_ne!(rig.current().await, Some(t(2)));
}

#[tokio::test]
async fn jump_without_play_preserves_paused_state() {
    let rig = started(3).await;
    rig.command(Command::Pause).await;
    assert_eq!(rig.sim.state(), PlayerState::Paused);

    rig.command(Command::Jump {
        position: 1,
        play: false,
    })
    .await;
    assert_eq!(rig.current().await, Some(t(2)));
    assert_eq!(rig.sim.state(), PlayerState::Paused);

    rig.command(Command::Jump {
        position: 0,
        play: false,
    })
    .await;
    assert_eq!(rig.current().await, Some(t(1)));
    assert_eq!(rig.sim.state(), PlayerState::Paused);
}

#[tokio::test]
async fn non_playing_jump_and_next_on_same_entry_do_not_restart() {
    let rig = started(1).await;
    rig.command(Command::SetRepeat(Repeat::All)).await;
    rig.advance(400).await;

    // Non-playing jump to the current head does not seek to 0 (ADR 0007).
    rig.command(Command::Jump {
        position: 0,
        play: false,
    })
    .await;
    assert_eq!(rig.sim.position_ms(), 400);

    // Next wrapping onto the sole entry does not restart it either.
    rig.command(Command::Next).await;
    assert_eq!(rig.sim.position_ms(), 400);
}

/// Starts a list of tracks 1 to `n`, to play through.
async fn started(n: u32) -> Rig {
    let rig = rig();
    rig.play_list(ts(1..=n), 0).await;
    rig
}

#[tokio::test]
async fn a_slow_refill_does_not_rewind_the_player() {
    let mut rig = started(8).await;
    rig.track_events();

    // Track 2 starts; the refill waits for the files...
    rig.files.gate.send_replace(false);
    rig.advance(1000).await;
    // ...and track 3 starts meanwhile.
    rig.advance(1000).await;
    assert_eq!(rig.sim.current(), Some(t(3)));
    rig.files.gate.send_replace(true);
    rig.settle().await;

    // The late refill was dropped; the tracklist follows the player.
    assert_eq!(rig.sim.dropped_windows(), 1);
    assert_eq!(rig.sim.current(), Some(t(3)));
    assert_eq!(rig.current().await, Some(t(3)));
    assert_eq!(rig.last_window(), (ts(2..=5), 1));
    rig.advance(300).await;
    assert_eq!(rig.sim.position_ms(), 300);
    let events = rig.track_events();
    assert_eq!(
        events,
        vec![
            PlaybackEvent::Started {
                track: t(2),
                duration_ms: Some(1000)
            },
            PlaybackEvent::Started {
                track: t(3),
                duration_ms: Some(1000)
            }
        ]
    );
}

#[tokio::test]
async fn an_edit_racing_with_the_player_loses() {
    let rig = started(8).await;
    rig.files.gate.send_replace(false);
    let playback = rig.playback.clone();
    let edit = tokio::spawn(async move {
        playback
            .command(Command::Move {
                from: 1,
                to: 2,
                queued: false,
            })
            .await
    });
    rig.settle().await;
    // The move is made in the tracklist, its window waits; the player goes
    // on to track 2 (the old order).
    rig.sim.advance(1000);
    rig.files.gate.send_replace(true);
    rig.settle().await;
    edit.await.unwrap();

    assert_eq!(rig.sim.current(), Some(t(2)));
    assert_eq!(rig.current().await, Some(t(2)));
    assert_eq!(rig.sim.dropped_windows(), 1);
    // The player's choice is the truth; the swapped track stays ahead.
    assert_eq!(rig.last_window(), (vec![t(1), t(2), t(3), t(4)], 1));
}

#[tokio::test]
async fn a_track_twice_in_a_list_plays_twice() {
    let mut rig = rig();
    rig.play_list(vec![t(1), t(1), t(2)], 0).await;
    rig.track_events();
    rig.advance(1000).await;
    assert_eq!(rig.current().await, Some(t(1)));
    assert_eq!(rig.playback.tracklist(|l| l.head()).await, Some(1));
    rig.advance(1000).await;
    assert_eq!(rig.current().await, Some(t(2)));
    rig.advance(1000).await;
    assert_eq!(rig.playback.state().borrow().status, PlayerState::Stopped);
    let started = rig.track_events();
    assert_eq!(
        started,
        vec![
            PlaybackEvent::Started {
                track: t(1),
                duration_ms: Some(1000)
            },
            PlaybackEvent::Started {
                track: t(2),
                duration_ms: Some(1000)
            }
        ]
    );

    // The playing track queued to play next: it plays again after itself.
    rig.play_list(ts(1..=3), 0).await;
    rig.command(Command::PlayNext(vec![t(1)])).await;
    rig.advance(1000).await;
    assert_eq!(rig.sim.current(), Some(t(1)));
    assert_eq!(rig.playback.tracklist(|l| l.queue_len()).await, 0);
    rig.advance(1000).await;
    assert_eq!(rig.current().await, Some(t(2)));
}

#[tokio::test]
async fn consecutive_failures_do_not_use_up_the_window() {
    let mut rig = rig();
    rig.files.add(2, "broken2.mp3");
    rig.files.add(3, "broken3.mp3");
    rig.play_list(ts(1..=5), 0).await;
    rig.track_events();
    rig.advance(1000).await;

    let events = rig.track_events();
    let failed: Vec<_> = events
        .iter()
        .filter_map(|event| match event {
            PlaybackEvent::Failed { track, .. } => Some(*track),
            _ => None,
        })
        .collect();
    assert_eq!(failed, vec![t(2), t(3)]);
    assert_eq!(rig.current().await, Some(t(4)));
    assert_eq!(rig.sim.current(), Some(t(4)));
    assert_eq!(rig.sim.state(), PlayerState::Playing);
    assert!(events.contains(&PlaybackEvent::Started {
        track: t(4),
        duration_ms: Some(1000)
    }));
}

#[tokio::test]
async fn a_list_of_broken_files_stops() {
    let rig = rig();
    for n in 1..=3 {
        rig.files.add(n, &format!("broken{n}.mp3"));
    }
    rig.play_list(ts(1..=3), 0).await;
    rig.command(Command::SetRepeat(Repeat::All)).await;
    rig.settle().await;
    assert_eq!(rig.playback.state().borrow().status, PlayerState::Stopped);
    let windows = rig.sim.windows().len();
    rig.settle().await;
    assert_eq!(rig.sim.windows().len(), windows);
}

#[tokio::test]
async fn repeat_one_plays_the_same_track_again() {
    let mut rig = started(3).await;
    rig.command(Command::SetRepeat(Repeat::One)).await;
    rig.track_events();
    let head = rig.playback.tracklist(|l| l.head()).await;
    for _ in 0..3 {
        rig.advance(1000).await;
    }
    assert_eq!(rig.playback.tracklist(|l| l.head()).await, head);
    assert_eq!(rig.current().await, Some(t(1)));
    assert_eq!(
        rig.track_events(),
        vec![
            PlaybackEvent::Started {
                track: t(1),
                duration_ms: Some(1000)
            };
            3
        ]
    );
    rig.command(Command::Next).await;
    assert_eq!(rig.current().await, Some(t(2)));
}

#[tokio::test]
async fn commands_are_followed_in_order_not_overwritten_by_late_news() {
    let rig = started(4).await;
    rig.sim.press(Command::Play);
    rig.playback.command(Command::Pause).await;
    assert_eq!(rig.sim.state(), PlayerState::Paused);
    rig.sim.press(Command::Toggle);
    rig.settle().await;
    // In the order they were made: the app's Pause now (paused), then the
    // system's Play (playing), then its Toggle (paused again).
    assert_eq!(rig.sim.state(), PlayerState::Paused);
    assert_eq!(rig.playback.state().borrow().status, PlayerState::Paused);
}

#[tokio::test]
async fn next_then_previous_before_the_player_is_heard_does_not_confuse_the_tracklist() {
    let mut rig = started(6).await;
    rig.track_events();

    // Both moves are made before the task sees the player's news.
    rig.playback.command(Command::Next).await;
    rig.playback.command(Command::Previous).await;
    rig.settle().await;
    assert_eq!(rig.current().await, Some(t(1)));
    assert_eq!(rig.sim.current(), Some(t(1)));
    assert_eq!(
        rig.track_events(),
        vec![PlaybackEvent::Started {
            track: t(1),
            duration_ms: Some(1000)
        }]
    );

    // The player reaches track 2 by itself: the tracklist follows.
    rig.advance(1000).await;
    assert_eq!(rig.sim.current(), Some(t(2)));
    assert_eq!(rig.current().await, Some(t(2)));
    assert_eq!(
        rig.track_events(),
        vec![PlaybackEvent::Started {
            track: t(2),
            duration_ms: Some(1000)
        }]
    );
    rig.advance(1000).await;
    assert_eq!(rig.current().await, Some(t(3)));
}

#[tokio::test]
async fn a_track_no_longer_ahead_in_the_tracklist_is_followed_all_the_same() {
    let rig = started(8).await;
    // The tracklist loses track 3 while the player, undisturbed, goes on
    // into the window it had: 2, then 3.
    rig.files.gate.send_replace(false);
    let playback = rig.playback.clone();
    let edit = tokio::spawn(async move { playback.command(Command::Remove(2)).await });
    rig.settle().await;
    rig.sim.advance(2000);
    assert_eq!(rig.sim.current(), Some(t(3)));
    rig.files.gate.send_replace(true);
    rig.settle().await;
    edit.await.unwrap();

    // Track 3 is not found ahead: the tracklist goes onto it all the same.
    assert_eq!(rig.current().await, Some(t(3)));
    assert_eq!(rig.sim.current(), Some(t(3)));
    assert_eq!(rig.sim.state(), PlayerState::Playing);
    assert_eq!(rig.last_window(), (vec![t(2), t(3), t(4), t(5)], 1));
}

#[tokio::test]
async fn an_insert_while_a_refill_waits_does_not_confuse_the_tracklist() {
    let rig = started(8).await;
    // The refill of PlayNext waits for the files; meanwhile 2 and 3 start.
    rig.files.gate.send_replace(false);
    let playback = rig.playback.clone();
    let edit = tokio::spawn(async move { playback.command(Command::PlayNext(vec![t(21)])).await });
    rig.settle().await;
    rig.sim.advance(2000);
    rig.files.gate.send_replace(true);
    rig.settle().await;
    edit.await.unwrap();
    rig.settle().await;

    assert_eq!(rig.sim.current(), Some(t(3)));
    assert_eq!(rig.current().await, Some(t(3)));
    assert_eq!(
        rig.playback.tracklist(|l| tracks_of(l.upcoming(1))).await,
        vec![t(21)]
    );
    assert_eq!(
        rig.playback
            .tracklist(|l| tracks_of(l.read_queue(0..l.queue_len())))
            .await,
        vec![t(21)]
    );
    assert_eq!(rig.last_window(), (vec![t(2), t(3), t(21), t(4)], 1));
}

#[tokio::test]
async fn repeat_one_with_a_broken_file_fails_once_and_stops() {
    let mut rig = rig();
    rig.files.add(1, "broken.mp3");
    rig.play_list(ts(1..=3), 0).await;
    rig.command(Command::SetRepeat(Repeat::One)).await;
    rig.track_events();
    rig.play_list(ts(1..=3), 0).await;
    rig.settle().await;
    let windows = rig.sim.windows().len();
    let failed = rig
        .track_events()
        .into_iter()
        .filter(|event| matches!(event, PlaybackEvent::Failed { .. }))
        .count();
    assert_eq!(failed, 1);
    assert_eq!(rig.playback.state().borrow().status, PlayerState::Stopped);
    rig.settle().await;
    rig.advance(5000).await;
    assert_eq!(rig.sim.windows().len(), windows);
}

#[tokio::test]
async fn failures_between_refills_still_reach_the_budget() {
    let rig = rig();
    for n in 1..=4 {
        rig.files.add(n, &format!("broken{n}.mp3"));
    }
    rig.play_list(ts(1..=4), 0).await;
    rig.command(Command::SetRepeat(Repeat::All)).await;
    // Each step lets the task run: the player's news come one at a time.
    for _ in 0..10 {
        rig.advance(1000).await;
    }
    assert_eq!(rig.playback.state().borrow().status, PlayerState::Stopped);
    let windows = rig.sim.windows().len();
    for _ in 0..5 {
        rig.advance(1000).await;
    }
    assert_eq!(rig.sim.windows().len(), windows);
}

#[tokio::test]
async fn a_pause_before_the_end_is_noticed_does_not_lose_it() {
    let rig = started(6).await;
    // The window (1, 2, 3) runs out; the task has not looked yet.
    rig.sim.advance(3000);
    rig.playback.command(Command::Pause).await;
    rig.settle().await;
    // The tracklist went on to 4 and stays paused.
    assert_eq!(rig.current().await, Some(t(4)));
    assert_eq!(rig.sim.current(), Some(t(4)));
    assert_eq!(rig.playback.state().borrow().status, PlayerState::Paused);
    assert_ne!(rig.sim.state(), PlayerState::Playing);

    rig.command(Command::Play).await;
    assert_eq!(rig.sim.state(), PlayerState::Playing);
    rig.advance(1000).await;
    assert_eq!(rig.current().await, Some(t(5)));
}

#[tokio::test]
async fn repeating_one_track_does_not_grow_what_is_remembered() {
    let mut rig = started(3).await;
    rig.command(Command::SetRepeat(Repeat::One)).await;
    rig.track_events();
    for _ in 0..50 {
        rig.advance(1000).await;
    }
    let started = rig
        .track_events()
        .into_iter()
        .filter(|event| {
            *event
                == PlaybackEvent::Started {
                    track: t(1),
                    duration_ms: Some(1000),
                }
        })
        .count();
    assert_eq!(started, 50);
    assert_eq!(rig.current().await, Some(t(1)));
    let (windows, entries) = rig.playback.retained().await;
    assert!(
        windows <= 3 && entries <= 12,
        "{windows} windows, {entries} entries"
    );
}

#[tokio::test]
async fn refills_an_asynchronous_player_never_applied_do_not_lose_the_entries() {
    let rig = rig();
    rig.sim.queue_commands(true);
    rig.play_list(ts(1..=12), 0).await;
    rig.sim.apply_queued();
    rig.settle().await;
    assert_eq!(rig.sim.current(), Some(t(1)));

    // Ten edits: one refill waits to be applied, one is wanted.
    for n in 21..=30 {
        rig.command(Command::AddToQueue(vec![t(n)])).await;
    }
    // The player goes on in the window it has: 2, then 3.
    rig.advance(2000).await;
    assert_eq!(rig.sim.current(), Some(t(3)));
    // Now the waiting refills come: all are rejected.
    rig.sim.apply_queued();
    rig.settle().await;
    rig.sim.apply_queued();
    rig.settle().await;
    assert!(rig.sim.dropped_windows() >= 1);

    assert_eq!(rig.sim.current(), Some(t(3)));
    assert_eq!(rig.current().await, Some(t(3)));
    assert_eq!(rig.playback.state().borrow().status, PlayerState::Playing);
    // The queue the user made is still ahead, in order.
    let added = rig
        .playback
        .tracklist(|l| tracks_of(l.read_queue(0..l.queue_len())))
        .await;
    assert_eq!(added, ts(21..=30));
    // And the player goes on into it.
    rig.advance(1000).await;
    rig.sim.apply_queued();
    rig.settle().await;
    assert_eq!(rig.current().await, Some(t(21)));
}

#[tokio::test]
async fn a_list_going_round_with_an_insert_plays_the_insert_then_the_next() {
    let rig = rig();
    rig.play_list(ts(1..=2), 1).await;
    rig.command(Command::SetRepeat(Repeat::All)).await;
    // The insert waits for the files; the player starts its prepared A, the
    // wrap of the list.
    rig.files.gate.send_replace(false);
    let playback = rig.playback.clone();
    let edit = tokio::spawn(async move { playback.command(Command::PlayNext(vec![t(21)])).await });
    rig.settle().await;
    rig.sim.advance(1000);
    rig.files.gate.send_replace(true);
    rig.settle().await;
    edit.await.unwrap();
    rig.settle().await;

    assert_eq!(rig.sim.current(), Some(t(1)));
    assert_eq!(rig.current().await, Some(t(1)));
    let entries = rig
        .playback
        .tracklist(|l| tracks_of(l.read(0..l.len())))
        .await;
    // PlayNext inserted t(21) after t(2), then the player wrapped back to t(1).
    assert_eq!(entries, vec![t(1), t(2), t(21)]);

    rig.advance(1000).await;
    assert_eq!(rig.current().await, Some(t(2)));
    rig.advance(1000).await;
    assert_eq!(rig.current().await, Some(t(21)));
    assert_eq!(rig.sim.current(), Some(t(21)));
}

#[tokio::test]
async fn twenty_tracks_inserted_before_the_prepared_one_stay_ahead() {
    let rig = rig();
    for n in 31..=50 {
        rig.files.add(n, &format!("{n}.mp3"));
    }
    rig.play_list(ts(1..=6), 0).await;
    rig.files.gate.send_replace(false);
    let playback = rig.playback.clone();
    let edit = tokio::spawn(async move { playback.command(Command::PlayNext(ts(31..=50))).await });
    rig.settle().await;
    rig.sim.advance(1000);
    rig.files.gate.send_replace(true);
    rig.settle().await;
    edit.await.unwrap();
    rig.settle().await;

    assert_eq!(rig.sim.current(), Some(t(2)));
    assert_eq!(rig.current().await, Some(t(2)));
    let (twos, added) = rig
        .playback
        .tracklist(|l| {
            let tape = tracks_of(l.read(0..l.len()));
            (
                tape.iter().filter(|track| **track == t(2)).count(),
                tracks_of(l.read_queue(0..l.queue_len())),
            )
        })
        .await;
    assert_eq!(twos, 1);
    assert_eq!(added, ts(31..=50));
}

#[tokio::test]
async fn twenty_laps_of_a_repeating_list_keep_the_memory_bounded() {
    let rig = started(4).await;
    rig.command(Command::SetRepeat(Repeat::All)).await;
    for _ in 0..80 {
        rig.advance(1000).await;
    }
    assert_eq!(rig.current().await, Some(t(1)));
    let (windows, entries) = rig.playback.retained().await;
    assert!(
        windows <= 3 && entries <= 12,
        "{windows} windows, {entries} entries"
    );
}

#[tokio::test]
async fn edits_while_paused_keep_the_memory_bounded() {
    let rig = started(6).await;
    rig.command(Command::Pause).await;
    for n in 0..30 {
        rig.command(Command::AddToQueue(vec![t(21 + n % 5)])).await;
        rig.command(Command::ClearQueue).await;
    }
    let (windows, entries) = rig.playback.retained().await;
    assert!(
        windows <= 2 && entries <= 8,
        "{windows} windows, {entries} entries"
    );
}

#[tokio::test]
async fn one_refill_at_a_time_is_in_flight() {
    let rig = rig();
    rig.sim.queue_commands(true);
    rig.play_list(ts(1..=8), 0).await;
    rig.sim.apply_queued();
    rig.settle().await;
    assert_eq!(rig.playback.retained().await.0, 1);

    // The player does not answer: 100 edits, one refill sent.
    for n in 0..100 {
        rig.command(Command::AddToQueue(vec![t(21 + n % 5)])).await;
        rig.command(Command::ClearQueue).await;
    }
    rig.command(Command::AddToQueue(vec![t(25), t(26)])).await;
    assert_eq!(rig.playback.retained().await.0, 2);

    // It answers: the one refill is applied, and one fresh refill follows,
    // from the tracklist as it is now.
    rig.sim.apply_queued();
    rig.settle().await;
    assert_eq!(rig.sim.windows().len(), 2);
    rig.sim.apply_queued();
    rig.settle().await;
    assert_eq!(rig.sim.windows().len(), 3);
    assert_eq!(rig.last_window(), (vec![t(1), t(25), t(26)], 0));
    assert_eq!(rig.playback.retained().await.0, 1);
}

#[tokio::test]
async fn a_dead_player_leaves_nothing_playing() {
    let rig = started(4).await;
    assert_eq!(rig.playback.state().borrow().status, PlayerState::Playing);
    let mut states = rig.playback.state();
    let mut events = rig.playback.events();
    rig.sim.close_events();
    // The player's only sender is gone: the channel closes.
    rig.settle().await;
    let state = rig.playback.state().borrow().clone();
    assert_eq!(state.status, PlayerState::Stopped);
    assert_eq!(rig.playback.retained().await, (0, 0));

    // A transport command with no live player does nothing.
    for command in [Command::Play, Command::Toggle, Command::Next] {
        rig.command(command).await;
        rig.settle().await;
        assert_eq!(rig.playback.state().borrow().status, PlayerState::Stopped);
        assert_eq!(rig.playback.retained().await, (0, 0));
    }

    // The next play makes a new player, on the same channels.
    while events.try_recv().is_ok() {}
    rig.play_list(ts(1..=3), 0).await;
    assert_eq!(rig.playback.state().borrow().status, PlayerState::Playing);
    assert_eq!(rig.sim.current(), Some(t(1)));
    assert_eq!(rig.sim.state(), PlayerState::Playing);
    states.changed().await.unwrap();
    assert_eq!(states.borrow().current, Some(t(1)));
    let mut saw_started = false;
    while let Ok(event) = events.try_recv() {
        if event
            == (PlaybackEvent::Started {
                track: t(1),
                duration_ms: Some(1000),
            })
        {
            saw_started = true;
        }
    }
    assert!(saw_started);
}

#[tokio::test]
async fn turning_the_queue_off_does_what_waited_first() {
    let rig = rig();
    rig.sim.queue_commands(true);
    rig.play_list(ts(1..=4), 0).await;
    rig.sim.apply_queued();
    rig.settle().await;
    rig.command(Command::Next).await;
    rig.sim.queue_commands(false);
    rig.command(Command::Seek(700)).await;
    assert_eq!(rig.sim.current(), Some(t(2)));
    assert_eq!(rig.sim.position_ms(), 700);
}

#[tokio::test]
async fn commands_reach_a_queueing_player_in_order() {
    let rig = rig();
    rig.sim.queue_commands(true);
    rig.play_list(ts(1..=4), 0).await;
    rig.sim.apply_queued();
    rig.settle().await;

    // Next, then a seek: the seek is for the new track.
    rig.command(Command::Next).await;
    rig.command(Command::Seek(700)).await;
    rig.sim.apply_queued();
    rig.settle().await;
    assert_eq!(rig.sim.current(), Some(t(2)));
    assert_eq!(rig.sim.position_ms(), 700);
}

/// A restart of the playing track is a new play for the app: `Started`
/// again, whichever way it was asked for.
#[tokio::test]
async fn starting_the_playing_track_over_says_started_again() {
    let mut rig = rig();
    rig.files
        .items
        .lock()
        .unwrap()
        .get_mut(&t(2))
        .unwrap()
        .duration_ms = Some(10_000);
    rig.play_list(ts(1..=4), 1).await;
    assert_eq!(
        rig.track_events(),
        vec![PlaybackEvent::Started {
            track: t(2),
            duration_ms: Some(10_000)
        }]
    );

    // "Previous" after more than 3 s.
    rig.advance(3500).await;
    rig.command(Command::Previous).await;
    assert_eq!(
        rig.track_events(),
        vec![PlaybackEvent::Started {
            track: t(2),
            duration_ms: Some(10_000)
        }]
    );

    // A jump to the head (a click on the entry playing).
    let head = rig.playback.tracklist(|l| l.head().unwrap()).await;
    rig.command(Command::Jump {
        position: head,
        play: true,
    })
    .await;
    assert_eq!(
        rig.track_events(),
        vec![PlaybackEvent::Started {
            track: t(2),
            duration_ms: Some(10_000)
        }]
    );

    // A seek stays within the play.
    rig.command(Command::Seek(5000)).await;
    assert!(rig.track_events().is_empty());
}

#[tokio::test]
async fn previous_at_the_start_of_the_tape_says_started_again() {
    let mut rig = rig();
    rig.play_list(ts(1..=4), 0).await;
    rig.track_events();
    rig.advance(100).await;
    rig.command(Command::Previous).await;
    assert_eq!(
        rig.track_events(),
        vec![PlaybackEvent::Started {
            track: t(1),
            duration_ms: Some(1000)
        }]
    );
}

#[tokio::test]
async fn interruptions_keep_intent_and_pause_during_one_prevents_resume() {
    let rig = rig();
    rig.play_list(ts(1..=3), 0).await;
    rig.advance(100).await;
    rig.sim.set_interrupted(true);
    rig.settle().await;
    assert!(rig.playback.state().borrow().interrupted);
    assert_eq!(rig.playback.state().borrow().status, PlayerState::Playing);
    rig.advance(5000).await;
    assert_eq!(rig.current().await, Some(t(1)));
    rig.sim.set_interrupted(false);
    rig.settle().await;
    assert!(!rig.playback.state().borrow().interrupted);
    rig.advance(900).await;
    assert_eq!(rig.current().await, Some(t(2)));
    rig.sim.set_interrupted(true);
    rig.settle().await;
    rig.command(Command::Pause).await;
    rig.sim.set_interrupted(false);
    rig.settle().await;
    rig.advance(5000).await;
    assert_eq!(rig.playback.state().borrow().status, PlayerState::Paused);
    assert_eq!(rig.current().await, Some(t(2)));
}

#[tokio::test]
async fn toggle_during_an_interruption_asks_to_play() {
    let rig = rig();
    rig.play_list(ts(1..=2), 0).await;
    rig.advance(100).await;
    rig.sim.set_interrupted(true);
    rig.settle().await;
    rig.command(Command::Toggle).await;
    assert_eq!(rig.playback.state().borrow().status, PlayerState::Playing);
    rig.sim.set_interrupted(false);
    rig.settle().await;
    rig.command(Command::Toggle).await;
    assert_eq!(rig.playback.state().borrow().status, PlayerState::Paused);
}

#[tokio::test]
async fn accounting_stream_orders_intent_starts_interruptions_and_stop() {
    let mut rig = rig();
    rig.files
        .items
        .lock()
        .unwrap()
        .get_mut(&t(1))
        .unwrap()
        .duration_ms = Some(1234);
    rig.play_list(ts(1..=2), 0).await;
    let mut events = Vec::new();
    while let Ok(event) = rig.events.try_recv() {
        events.push(event);
    }
    assert_eq!(
        events,
        vec![
            PlaybackEvent::Status(PlayerState::Playing),
            PlaybackEvent::Started {
                track: t(1),
                duration_ms: Some(1234)
            }
        ]
    );
    rig.command(Command::Pause).await;
    rig.command(Command::Play).await;
    rig.sim.set_interrupted(true);
    rig.settle().await;
    rig.sim.set_interrupted(false);
    rig.settle().await;
    rig.sim.set_interrupted(true);
    rig.settle().await;
    rig.command(Command::Stop).await;
    while let Ok(event) = rig.events.try_recv() {
        events.push(event);
    }
    assert_eq!(
        &events[2..],
        &[
            PlaybackEvent::Status(PlayerState::Paused),
            PlaybackEvent::Status(PlayerState::Playing),
            PlaybackEvent::Interrupted(true),
            PlaybackEvent::Interrupted(false),
            PlaybackEvent::Interrupted(true),
            PlaybackEvent::Status(PlayerState::Stopped),
            PlaybackEvent::Interrupted(false),
        ]
    );
    assert!(!rig.playback.state().borrow().interrupted);
    rig.command(Command::Play).await;
    assert!(!rig.playback.state().borrow().interrupted);
    rig.advance(1234).await;
    assert_eq!(rig.current().await, Some(t(2)));
}

#[tokio::test]
async fn closing_a_session_rejects_commands_from_clones_and_system_controls() {
    let rig = rig();
    rig.play_list(ts(1..=3), 0).await;
    let clone = rig.playback.clone();
    rig.playback.close().await;
    clone.command(Command::Play).await;
    clone
        .command(Command::PlayList {
            tracks: ts(1..=3),
            start: 0,
            shuffle: None,
        })
        .await;
    rig.sim.press(Command::Play);
    rig.sim.set_interrupted(true);
    rig.settle().await;
    assert_eq!(clone.state().borrow().status, PlayerState::Stopped);
    assert!(!clone.state().borrow().interrupted);
    assert_eq!(rig.sim.state(), PlayerState::Stopped);
}

#[tokio::test]
async fn the_event_stream_ends_after_close() {
    let mut rig = rig();
    rig.play_list(ts(1..=3), 0).await;
    rig.track_events();
    while rig.events.try_recv().is_ok() {}
    rig.playback.close().await;
    rig.settle().await;
    // What was queued, then a final Stopped, then the stream ends.
    let mut events = Vec::new();
    loop {
        match rig.events.recv().await {
            Ok(event) => events.push(event),
            Err(broadcast::error::RecvError::Closed) => break,
            Err(broadcast::error::RecvError::Lagged(_)) => continue,
        }
    }
    assert!(events.contains(&PlaybackEvent::Status(PlayerState::Stopped)));
    // A subscriber after close ends at once.
    let mut late = rig.playback.events();
    assert!(matches!(
        late.recv().await,
        Err(broadcast::error::RecvError::Closed)
    ));
}

#[tokio::test]
async fn the_position_is_anchored_on_play_pause_seek_and_started() {
    let rig = rig();
    // Nothing yet: 0.
    assert_eq!(rig.playback.state().borrow().position.ms, 0);
    rig.play_list(ts(1..=3), 0).await;
    let state = rig.playback.state().borrow().clone();
    assert_eq!(state.position.ms, 0);
    assert!(state.position.at.elapsed().as_secs() < 5);

    // Playing moves the player; the anchor follows on the next publish.
    rig.advance(400).await;
    rig.command(Command::Pause).await;
    let state = rig.playback.state().borrow().clone();
    assert_eq!(state.status, PlayerState::Paused);
    assert_eq!(state.position.ms, 400);

    // A seek anchors at once, without waiting for the player.
    rig.command(Command::Seek(700)).await;
    let state = rig.playback.state().borrow().clone();
    assert_eq!(state.position.ms, 700);

    // Playing on, the next track starts anchored at its beginning.
    rig.command(Command::Play).await;
    rig.advance(200).await;
    rig.command(Command::Next).await;
    rig.settle().await;
    let state = rig.playback.state().borrow().clone();
    assert_eq!(state.current, Some(t(2)));
    assert_eq!(state.position.ms, 0);
}

#[tokio::test]
async fn an_explicit_move_anchors_at_zero_before_the_player_applies_it() {
    let rig = rig();
    rig.play_list(ts(1..=3), 0).await;
    rig.advance(400).await;
    // An asynchronous player: the window waits for `apply_queued`, so the
    // snapshot the publish reads still holds the old item's position.
    rig.sim.queue_commands(true);
    rig.playback.command(Command::Next).await;
    let state = rig.playback.state().borrow().clone();
    assert_eq!(state.current, Some(t(2)));
    assert_eq!(state.position.ms, 0);
    assert_eq!(rig.sim.position_ms(), 400);
    rig.sim.queue_commands(false);
    rig.settle().await;
    let state = rig.playback.state().borrow().clone();
    assert_eq!(state.current, Some(t(2)));
    assert_eq!(state.position.ms, 0);
}

#[tokio::test]
async fn close_returns_promptly_while_a_command_awaits_tracks() {
    use std::future::Future;
    use tokio::sync::Semaphore;
    struct StuckTracks(Arc<Semaphore>);
    impl Tracks for StuckTracks {
        fn item<'a>(
            &'a self,
            track: TrackId,
        ) -> Pin<Box<dyn Future<Output = Option<Item>> + Send + 'a>> {
            Box::pin(async move {
                self.0.acquire().await.unwrap().forget();
                Some(Item {
                    id: 0,
                    track,
                    path: "/music/a.flac".into(),
                    title: "A".into(),
                    artist: "B".into(),
                    album: None,
                    cover: None,
                    duration_ms: Some(10_000),
                    gain: 1.0,
                })
            })
        }
    }
    let gate = Arc::new(Semaphore::new(0));
    let players = Arc::new(TestPlayers {
        handles: Mutex::default(),
        queueing: AtomicBool::new(false),
    });
    let playback = Playback::new(players, Arc::new(StuckTracks(gate.clone())));
    // Stuck inside Playback, in its catalog lookup, holding the lock.
    let stuck = playback.clone();
    let command = tokio::spawn(async move {
        stuck.command(Command::PlayTrack(t(1))).await;
    });
    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    let started = std::time::Instant::now();
    tokio::time::timeout(std::time::Duration::from_millis(300), playback.close())
        .await
        .expect("close returns promptly");
    assert!(started.elapsed() < std::time::Duration::from_millis(600));
    assert_eq!(playback.state().borrow().status, PlayerState::Stopped);
    // It resumes after close: nothing plays.
    gate.add_permits(10);
    command.await.unwrap();
    assert_eq!(playback.state().borrow().status, PlayerState::Stopped);
    playback.command(Command::Play).await;
    assert_eq!(playback.state().borrow().status, PlayerState::Stopped);
}

#[tokio::test]
async fn position_moves_only_while_playing_and_not_interrupted() {
    use tape_player::Position;
    let moving = Position {
        ms: 1000,
        at: std::time::Instant::now() - std::time::Duration::from_millis(200),
        moving: true,
    };
    let now = moving.now();
    assert!((1200..1500).contains(&now), "got {now}");
    assert_eq!(
        Position {
            moving: false,
            ..moving
        }
        .now(),
        1000
    );
    // `moving` is playing and not interrupted, set when published.
    let rig = rig();
    rig.play_list(ts(1..=3), 0).await;
    assert!(rig.playback.state().borrow().position.moving);
    rig.sim.set_interrupted(true);
    rig.settle().await;
    assert!(!rig.playback.state().borrow().position.moving);
    rig.sim.set_interrupted(false);
    rig.command(Command::Pause).await;
    assert!(!rig.playback.state().borrow().position.moving);
}

#[tokio::test]
async fn clearing_pending_entries_preserves_current_occurrence_position_and_intent() {
    for command in [Command::Clear, Command::ClearQueue] {
        for paused in [false, true] {
            let mut rig = rig();
            rig.play_list(ts(1..=5), 1).await;
            rig.command(Command::AddToQueue(ts(21..=22))).await;
            rig.advance(400).await;
            if paused {
                rig.command(Command::Pause).await;
            }
            let current = rig.playback.tracklist(|l| l.current()).await;
            let intent = rig.sim.state();
            rig.track_events();
            rig.command(command.clone()).await;
            assert_eq!(rig.playback.tracklist(|l| l.current()).await, current);
            assert_eq!(rig.sim.current(), Some(t(2)));
            assert_eq!(rig.sim.position_ms(), 400);
            assert_eq!(rig.sim.state(), intent);
            assert_eq!(rig.playback.tracklist(|l| l.queue_len()).await, 0);
            assert!(
                rig.track_events().is_empty(),
                "clear must not start another listen"
            );
            let remaining = if command == Command::Clear {
                Vec::new()
            } else {
                ts(3..=5)
            };
            assert_eq!(
                rig.playback.tracklist(|l| tracks_of(l.upcoming(10))).await,
                remaining
            );
            if command == Command::Clear && !paused {
                rig.advance(600).await;
                assert_eq!(rig.sim.state(), PlayerState::Stopped);
                assert!(
                    rig.track_events().is_empty(),
                    "cleared tracks must not start afterward"
                );
            }
        }
    }
}

#[tokio::test]
async fn clearing_a_restored_tracklist_does_not_create_a_native_player() {
    let rig = rig();
    rig.play_list(ts(1..=5), 1).await;
    rig.command(Command::AddToQueue(ts(21..=22))).await;
    let tracklist = rig.playback.tracklist(|l| l.clone()).await;
    let players = Arc::new(TestPlayers {
        handles: Mutex::default(),
        queueing: AtomicBool::new(false),
    });
    let playback = Playback::with_tracklist(players.clone(), rig.files.clone(), tracklist);
    playback.command(Command::Clear).await;
    assert!(players.handles.lock().unwrap().is_empty());
    assert_eq!(playback.state().borrow().status, PlayerState::Stopped);
    assert_eq!(
        playback.tracklist(|l| tracks_of(l.read(0..l.len()))).await,
        ts(1..=2)
    );
    assert!(playback.tracklist(|l| l.upcoming(1).is_empty()).await);
}

#[tokio::test]
async fn editing_a_restored_tracklist_does_not_create_a_native_player() {
    let rig = rig();
    rig.play_list(ts(1..=5), 1).await;
    rig.command(Command::AddToQueue(ts(21..=22))).await;
    // Tape is [1, 2*, 21, 22, 3, 4, 5], queue is 2..4.
    let tracklist = rig.playback.tracklist(|l| l.clone()).await;
    let players = Arc::new(TestPlayers {
        handles: Mutex::default(),
        queueing: AtomicBool::new(false),
    });
    let playback = Playback::with_tracklist(players.clone(), rig.files.clone(), tracklist);
    playback
        .command(Command::Move {
            from: 2,
            to: 3,
            queued: true,
        })
        .await;
    playback.command(Command::Remove(3)).await;
    playback
        .command(Command::Move {
            from: 4,
            to: 5,
            queued: false,
        })
        .await;
    assert!(players.handles.lock().unwrap().is_empty());
    assert_eq!(playback.state().borrow().status, PlayerState::Stopped);
    assert_eq!(
        playback
            .tracklist(|l| tracks_of(l.read_queue(0..l.queue_len())))
            .await,
        vec![t(22)]
    );
    assert_eq!(
        playback.tracklist(|l| tracks_of(l.read(0..l.len()))).await,
        vec![t(1), t(2), t(22), t(3), t(5), t(4)]
    );
}

/// What reopening the library makes of the rig's tracklist: a `Playback`
/// on it, with no player yet.
fn restored(
    rig: &Rig,
    tracklist: tape_player::Tracklist<Occurrence>,
) -> (Playback, Arc<TestPlayers>) {
    let players = Arc::new(TestPlayers {
        handles: Mutex::default(),
        queueing: AtomicBool::new(false),
    });
    let playback = Playback::with_tracklist(players.clone(), rig.files.clone(), tracklist);
    (playback, players)
}

fn last_player(players: &TestPlayers) -> SimHandle {
    players
        .handles
        .lock()
        .unwrap()
        .last()
        .cloned()
        .expect("a player was made")
}

#[tokio::test]
async fn a_restored_tracklist_goes_on_where_it_was_paused() {
    let rig = rig();
    rig.play_list(ts(1..=5), 1).await;
    rig.advance(400).await;
    rig.command(Command::Pause).await;
    let tracklist = rig.playback.tracklist(|l| l.clone()).await;

    let (playback, players) = restored(&rig, tracklist);
    let state = playback.state().borrow().clone();
    assert_eq!(
        (state.current, state.status),
        (Some(t(2)), PlayerState::Stopped)
    );
    assert_eq!(state.position.ms, 400);
    playback.command(Command::Play).await;
    rig.settle().await;
    let player = last_player(&players);
    assert_eq!(player.current(), Some(t(2)));
    assert_eq!(player.state(), PlayerState::Playing);
    assert_eq!(player.position_ms(), 400);

    // Only the first start goes on: the same entry played again starts over.
    playback
        .command(Command::Jump {
            position: 1,
            play: true,
        })
        .await;
    rig.settle().await;
    assert_eq!(last_player(&players).position_ms(), 0);
}

#[tokio::test]
async fn a_restored_position_is_for_its_entry_only() {
    let rig = rig();
    rig.play_list(ts(1..=5), 1).await;
    rig.advance(400).await;
    rig.command(Command::Pause).await;
    let tracklist = rig.playback.tracklist(|l| l.clone()).await;

    let (playback, players) = restored(&rig, tracklist);
    playback.command(Command::Next).await;
    rig.settle().await;
    let state = playback.state().borrow().clone();
    assert_eq!((state.current, state.position.ms), (Some(t(3)), 0));
    assert_eq!(last_player(&players).position_ms(), 0);
}

#[tokio::test]
async fn a_seek_before_the_restored_entry_plays_moves_where_it_starts() {
    let rig = rig();
    rig.play_list(ts(1..=5), 1).await;
    rig.advance(400).await;
    rig.command(Command::Pause).await;
    let tracklist = rig.playback.tracklist(|l| l.clone()).await;

    let (playback, players) = restored(&rig, tracklist);
    playback.command(Command::Seek(700)).await;
    assert!(players.handles.lock().unwrap().is_empty());
    assert_eq!(playback.state().borrow().position.ms, 700);
    // Saved: reopened again, it would be there.
    assert_eq!(playback.tracklist(|l| l.saved_position()).await, Some(700));
    playback.command(Command::Play).await;
    rig.settle().await;
    assert_eq!(last_player(&players).position_ms(), 700);
}

#[tokio::test]
async fn a_tracklist_played_to_its_end_restores_at_the_beginning() {
    let rig = rig();
    rig.play_list(ts(1..=2), 1).await;
    rig.advance(400).await;
    rig.command(Command::Seek(500)).await;
    rig.command(Command::Play).await;
    rig.advance(1000).await;
    assert_eq!(rig.playback.state().borrow().status, PlayerState::Stopped);
    let tracklist = rig.playback.tracklist(|l| l.clone()).await;

    let (playback, _) = restored(&rig, tracklist);
    assert_eq!(playback.state().borrow().position.ms, 0);
}

#[tokio::test]
async fn closing_saves_the_position_as_published() {
    let rig = rig();
    rig.play_list(ts(1..=5), 1).await;
    // Published at 300, and moving on since, by the clock.
    rig.command(Command::Seek(300)).await;
    rig.playback.close().await;
    let tracklist = rig.playback.tracklist(|l| l.clone()).await;

    let (playback, _) = restored(&rig, tracklist);
    let ms = playback.state().borrow().position.ms;
    assert!((300..400).contains(&ms), "{ms}");
}

#[tokio::test]
async fn a_list_played_to_its_end_and_closed_restores_at_the_beginning() {
    let rig = rig();
    rig.play_list(ts(1..=2), 1).await;
    rig.advance(1500).await;
    assert_eq!(rig.playback.state().borrow().status, PlayerState::Stopped);
    rig.command(Command::Pause).await;
    rig.playback.close().await;
    let tracklist = rig.playback.tracklist(|l| l.clone()).await;

    let (playback, _) = restored(&rig, tracklist);
    assert_eq!(playback.state().borrow().position.ms, 0);
}

#[tokio::test]
async fn a_restored_entry_resumes_on_play_only() {
    let rig = rig();
    rig.play_list(ts(1..=5), 1).await;
    rig.advance(400).await;
    rig.command(Command::Pause).await;
    let tracklist = rig.playback.tracklist(|l| l.clone()).await;

    // Clicking the current row starts it over.
    let (playback, players) = restored(&rig, tracklist.clone());
    playback
        .command(Command::Jump {
            position: 1,
            play: true,
        })
        .await;
    rig.settle().await;
    assert_eq!(last_player(&players).position_ms(), 0);

    // Its file gone, the next entry plays from its beginning.
    rig.files.remove(2);
    let (playback, players) = restored(&rig, tracklist);
    playback.command(Command::Play).await;
    rig.settle().await;
    let player = last_player(&players);
    assert_eq!(player.current(), Some(t(3)));
    assert_eq!(player.position_ms(), 0);
}

#[tokio::test]
async fn a_seek_while_stopped_moves_where_play_starts() {
    let rig = rig();
    rig.play_list(ts(1..=5), 1).await;
    rig.command(Command::Stop).await;
    rig.command(Command::Seek(600)).await;
    assert_eq!(rig.playback.state().borrow().position.ms, 600);
    rig.command(Command::Play).await;
    assert_eq!(rig.sim.current(), Some(t(2)));
    assert_eq!(rig.sim.position_ms(), 600);
}

#[tokio::test]
async fn clearing_the_tracklist_forgets_the_position() {
    let rig = rig();
    rig.play_list(ts(1..=5), 1).await;
    rig.command(Command::Seek(600)).await;
    let mut tracklist = rig.playback.tracklist(|l| l.clone()).await;
    assert_eq!(tracklist.saved_position(), Some(600));
    tracklist.clear();
    assert_eq!(tracklist.take_error(), None);
    let mut source = tracklist.source();
    source
        .push_with(|id| Occurrence { track: t(2), id })
        .unwrap();
    tracklist.create(source.finish().unwrap(), 0, None);
    assert_eq!(tracklist.saved_position(), None);
}

#[tokio::test]
async fn command_at_version_applies_only_when_tracklist_version_matches() {
    let rig = started(4).await;
    rig.command(Command::AddToQueue(ts(21..=23))).await;
    let version = rig.playback.state().borrow().version;

    // Matching version applies and advances the tracklist version.
    assert!(
        rig.playback
            .command_at_version(version, Command::Remove(1))
            .await
    );
    // Replaying with the old version is atomically dropped.
    assert!(
        !rig.playback
            .command_at_version(version, Command::Remove(1))
            .await
    );
    assert_eq!(
        rig.playback
            .tracklist(|l| tracks_of(l.read_queue(0..l.queue_len())))
            .await,
        vec![t(22), t(23)]
    );
}

#[tokio::test]
async fn seek_occurrence_drops_seeks_after_the_current_occurrence_changes() {
    let rig = rig();
    // Same track appears twice in a row with distinct occurrence ids.
    rig.play_list(vec![t(1), t(1), t(2)], 0).await;
    let first_occ = rig.playback.state().borrow().current_occurrence.unwrap();

    assert!(rig.playback.seek_occurrence(first_occ, 450).await);
    assert_eq!(rig.sim.position_ms(), 450);

    // Advance to the second occurrence of the same track.
    rig.command(Command::Next).await;
    let second_occ = rig.playback.state().borrow().current_occurrence.unwrap();
    assert_ne!(first_occ, second_occ);
    assert_eq!(rig.sim.position_ms(), 0);

    // A stale seek for the first occurrence is dropped even though TrackId matches.
    assert!(!rig.playback.seek_occurrence(first_occ, 800).await);
    assert_eq!(rig.sim.position_ms(), 0);

    assert!(rig.playback.seek_occurrence(second_occ, 600).await);
    assert_eq!(rig.sim.position_ms(), 600);

    // Returning to the first occurrence via Previous assigns a new revision, so
    // a seek carrying the first visit's revision is still rejected (ABA-safe).
    rig.command(Command::Previous).await;
    let revisited_occ = rig.playback.state().borrow().current_occurrence.unwrap();
    assert_ne!(revisited_occ, first_occ);
    assert_ne!(revisited_occ, second_occ);
    assert_eq!(rig.sim.position_ms(), 0);
    assert!(!rig.playback.seek_occurrence(first_occ, 700).await);
    assert_eq!(rig.sim.position_ms(), 0);
    assert!(rig.playback.seek_occurrence(revisited_occ, 350).await);
    assert_eq!(rig.sim.position_ms(), 350);
}

#[tokio::test]
async fn paused_skip_keeps_zero_position_across_in_flight_events() {
    let rig = rig();
    rig.files
        .items
        .lock()
        .unwrap()
        .get_mut(&t(1))
        .unwrap()
        .duration_ms = Some(10_000);
    rig.files
        .items
        .lock()
        .unwrap()
        .get_mut(&t(2))
        .unwrap()
        .duration_ms = Some(10_000);
    rig.play_list(ts(1..=3), 0).await;
    rig.advance(4_500).await;
    rig.command(Command::Pause).await;
    assert_eq!(rig.playback.state().borrow().position.ms, 4_500);

    // Hold the player's command queue so its snapshot still reports the old track's position.
    rig.sim.queue_commands(true);
    rig.command(Command::Next).await;
    assert_eq!(rig.playback.state().borrow().current, Some(t(2)));
    assert_eq!(rig.playback.state().borrow().position.ms, 0);

    // Events or commands arriving before the player acknowledges the new window must not
    // overwrite the new track's position with the old track's stale snapshot.
    rig.sim.set_interrupted(true);
    rig.settle().await;
    assert_eq!(rig.playback.state().borrow().position.ms, 0);
    rig.sim.set_interrupted(false);
    rig.settle().await;
    assert_eq!(rig.playback.state().borrow().position.ms, 0);
    rig.command(Command::SetRepeat(Repeat::All)).await;
    assert_eq!(rig.playback.state().borrow().position.ms, 0);

    // Previous before the window is applied must also see 0 ms, not 4500 ms.
    rig.command(Command::Previous).await;
    assert_eq!(rig.playback.state().borrow().current, Some(t(1)));
    assert_eq!(rig.playback.state().borrow().position.ms, 0);

    // Skip again and let the player apply the queued windows; position stays at 0.
    rig.command(Command::Next).await;
    rig.sim.apply_queued();
    rig.settle().await;
    assert_eq!(rig.playback.state().borrow().current, Some(t(2)));
    assert_eq!(rig.playback.state().borrow().status, PlayerState::Paused);
    assert_eq!(rig.playback.state().borrow().position.ms, 0);
}

#[tokio::test]
async fn paused_seek_before_window_ack_is_not_clobbered_by_ack() {
    let rig = rig();
    for id in [1, 2] {
        rig.files
            .items
            .lock()
            .unwrap()
            .get_mut(&t(id))
            .unwrap()
            .duration_ms = Some(10_000);
    }
    rig.play_list(ts(1..=2), 0).await;
    rig.advance(4_500).await;
    rig.command(Command::Pause).await;

    rig.sim.queue_commands(true);
    rig.command(Command::Next).await;
    // The player applies the window and queues its Window ack at position 0,
    // before Playback handles that ack.
    rig.sim.apply_queued();
    // User seeks before the ack is processed; the seek is still queued on the player.
    rig.playback.command(Command::Seek(5_000)).await;
    assert_eq!(rig.playback.state().borrow().position.ms, 5_000);
    // Now Playback handles the Window ack while the player's snapshot is still 0.
    rig.settle().await;
    assert_eq!(rig.playback.state().borrow().position.ms, 5_000);
    // Player finishes applying the seek; both stay aligned at 5000 ms.
    rig.sim.apply_queued();
    rig.settle().await;
    assert_eq!(rig.sim.position_ms(), 5_000);
    assert_eq!(rig.playback.state().borrow().position.ms, 5_000);
}

#[tokio::test]
async fn stopped_next_then_seek_keeps_seek_position_before_window_ack() {
    let rig = rig();
    rig.play_list(ts(1..=2), 0).await;
    rig.command(Command::Stop).await;

    rig.sim.queue_commands(true);
    rig.command(Command::Next).await;
    rig.command(Command::Seek(150)).await;
    assert_eq!(rig.playback.state().borrow().position.ms, 150);

    rig.sim.apply_queued();
    rig.settle().await;
    assert_eq!(rig.playback.state().borrow().position.ms, 150);
}
