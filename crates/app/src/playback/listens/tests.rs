use super::*;
use tape_core::ops::OpId;

fn track(n: u32) -> TrackId {
    TrackId(OpId::new(tape_core::ops::DeviceId(1), n))
}

fn secs(n: u64) -> Duration {
    Duration::from_secs(n)
}

/// A clock the test moves.
struct Clock(Instant);

impl Clock {
    fn at(&mut self, seconds: u64) -> Instant {
        self.0 + secs(seconds)
    }
}

fn clock() -> Clock {
    Clock(Instant::now())
}

#[test]
fn a_track_skipped_through_is_not_a_listen() {
    let mut clock = clock();
    let mut listens = Listens::default();
    listens.playing(clock.at(0));
    assert!(
        listens
            .started(track(1), Some(200_000), clock.at(0))
            .is_empty()
    );
    // Next, 0.4 s later: nothing heard, nothing written.
    assert!(
        listens
            .started(track(2), Some(200_000), clock.at(0))
            .is_empty()
    );
    assert!(listens.stopped(clock.at(0)).is_empty());
}

#[test]
fn a_play_is_a_listen_after_half_a_short_track() {
    let mut clock = clock();
    let mut listens = Listens::default();
    listens.playing(clock.at(0));
    listens.started(track(1), Some(20_000), clock.at(0));
    // 9 s of 20: not yet; only the time is written.
    let writes = listens.started(track(2), Some(20_000), clock.at(9));
    assert_eq!(writes, vec![Write::ListeningTime(track(1), 9)]);
    // 10 s: a listen.
    let writes = listens.stopped(clock.at(19));
    assert_eq!(
        writes,
        vec![Write::Listen(track(2)), Write::ListeningTime(track(2), 10)]
    );
}

#[test]
fn a_long_track_is_a_listen_after_four_minutes_and_unknown_too() {
    for duration in [Some(20 * 60_000), None] {
        let mut clock = clock();
        let mut listens = Listens::default();
        listens.playing(clock.at(0));
        listens.started(track(1), duration, clock.at(0));
        let writes = listens.paused(clock.at(239));
        assert_eq!(writes, vec![Write::ListeningTime(track(1), 239)]);
        listens.playing(clock.at(239));
        let writes = listens.stopped(clock.at(241));
        assert_eq!(
            writes,
            vec![Write::Listen(track(1)), Write::ListeningTime(track(1), 2)]
        );
    }
}

#[test]
fn paused_time_is_not_heard() {
    let mut clock = clock();
    let mut listens = Listens::default();
    listens.playing(clock.at(0));
    listens.started(track(1), Some(100_000), clock.at(0));
    assert_eq!(
        listens.paused(clock.at(30)),
        vec![Write::ListeningTime(track(1), 30)]
    );
    // An hour paused, then 10 s more: 40 s heard, not yet half of 100 s.
    listens.playing(clock.at(3630));
    assert_eq!(
        listens.stopped(clock.at(3640)),
        vec![Write::ListeningTime(track(1), 10)]
    );
}

#[test]
fn pausing_then_resuming_counts_one_listen_at_most() {
    let mut clock = clock();
    let mut listens = Listens::default();
    listens.playing(clock.at(0));
    listens.started(track(1), Some(60_000), clock.at(0));
    assert_eq!(
        listens.paused(clock.at(40)),
        vec![Write::Listen(track(1)), Write::ListeningTime(track(1), 40)]
    );
    // Pausing again with nothing new writes nothing.
    assert!(listens.paused(clock.at(41)).is_empty());
    listens.playing(clock.at(50));
    assert_eq!(
        listens.stopped(clock.at(60)),
        vec![Write::ListeningTime(track(1), 10)]
    );
}

#[test]
fn starting_over_is_two_plays() {
    let mut clock = clock();
    let mut listens = Listens::default();
    listens.playing(clock.at(0));
    listens.started(track(1), Some(20_000), clock.at(0));
    let first = listens.started(track(1), Some(20_000), clock.at(12));
    assert_eq!(
        first,
        vec![Write::Listen(track(1)), Write::ListeningTime(track(1), 12)]
    );
    let second = listens.stopped(clock.at(24));
    assert_eq!(
        second,
        vec![Write::Listen(track(1)), Write::ListeningTime(track(1), 12)]
    );
}

#[test]
fn a_start_while_paused_hears_nothing_until_it_plays() {
    let mut clock = clock();
    let mut listens = Listens::default();
    listens.started(track(1), Some(20_000), clock.at(0));
    listens.playing(clock.at(100));
    assert_eq!(
        listens.stopped(clock.at(103)),
        vec![Write::ListeningTime(track(1), 3)]
    );
}
#[test]
fn interrupted_time_is_not_heard_and_resumption_keeps_one_play() {
    let mut clock = clock();
    let mut listens = Listens::default();
    listens.playing(clock.at(0));
    listens.started(track(1), Some(20_000), clock.at(0));
    assert_eq!(
        listens.interrupted(true, clock.at(6)),
        vec![Write::ListeningTime(track(1), 6)]
    );
    assert!(listens.interrupted(true, clock.at(20)).is_empty());
    assert!(listens.interrupted(false, clock.at(100)).is_empty());
    assert_eq!(
        listens.stopped(clock.at(104)),
        vec![Write::Listen(track(1)), Write::ListeningTime(track(1), 4)]
    );
}

#[test]
fn pause_during_interruption_prevents_heard_time_resuming() {
    let mut clock = clock();
    let mut listens = Listens::default();
    listens.playing(clock.at(0));
    listens.started(track(1), Some(20_000), clock.at(0));
    assert_eq!(
        listens.interrupted(true, clock.at(3)),
        vec![Write::ListeningTime(track(1), 3)]
    );
    assert!(listens.paused(clock.at(30)).is_empty());
    assert!(listens.interrupted(false, clock.at(40)).is_empty());
    assert!(listens.stopped(clock.at(100)).is_empty());
}

#[test]
fn start_during_interruption_is_not_heard_until_it_ends() {
    let mut clock = clock();
    let mut listens = Listens::default();
    listens.playing(clock.at(0));
    listens.interrupted(true, clock.at(0));
    listens.started(track(1), None, clock.at(10));
    listens.playing(clock.at(20));
    assert!(listens.interrupted(false, clock.at(100)).is_empty());
    assert_eq!(
        listens.stopped(clock.at(102)),
        vec![Write::ListeningTime(track(1), 2)]
    );
}
#[test]
fn lost_events_end_the_old_play_at_the_last_read_event() {
    let mut clock = clock();
    let mut listens = Listens::default();
    listens.playing(clock.at(0));
    listens.started(track(1), Some(20_000), clock.at(0));
    assert_eq!(
        listens.paused(clock.at(5)),
        vec![Write::ListeningTime(track(1), 5)]
    );
    listens.playing(clock.at(5));
    assert!(listens.lagged(clock.at(5)).is_empty());
    listens.playing(clock.at(200));
    assert!(listens.stopped(clock.at(203)).is_empty());
}
