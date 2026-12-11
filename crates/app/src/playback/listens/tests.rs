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

    fn at_ms(&mut self, millis: u64) -> Instant {
        self.0 + Duration::from_millis(millis)
    }
}

fn clock() -> Clock {
    Clock(Instant::now())
}

fn play(track: TrackId, seconds: u32) -> Write {
    Write { track, seconds }
}

#[test]
fn a_track_skipped_through_is_not_a_listen() {
    let mut clock = clock();
    let mut listens = Listens::default();
    listens.playing(clock.at(0));
    assert!(
        listens
            .started(track(1), Some(200_000), clock.at(0))
            .is_none()
    );
    // Next, 0.4 s later: below threshold, nothing written.
    assert!(
        listens
            .started(track(2), Some(200_000), clock.at_ms(400))
            .is_none()
    );
    assert!(listens.stopped(clock.at_ms(800)).is_none());
}

#[test]
fn skip_before_threshold_writes_nothing_and_reaching_it_writes_once() {
    let mut clock = clock();
    let mut listens = Listens::default();
    listens.playing(clock.at(0));
    listens.started(track(1), Some(20_000), clock.at(0));
    // 9 s of 20: skipped before half, writes nothing.
    assert!(
        listens
            .started(track(2), Some(20_000), clock.at(9))
            .is_none()
    );
    // 10 s of 20: reaches half, writes total heard time when play ends.
    assert_eq!(listens.stopped(clock.at(19)), Some(play(track(2), 10)));
}

#[test]
fn a_long_track_is_a_listen_after_four_minutes_and_unknown_too() {
    for duration in [Some(20 * 60_000), None] {
        let mut clock = clock();
        let mut listens = Listens::default();
        listens.playing(clock.at(0));
        listens.started(track(1), duration, clock.at(0));
        // Stopping at 239 s is just shy of 4 minutes: writes nothing.
        assert!(listens.stopped(clock.at(239)).is_none());

        listens.playing(clock.at(300));
        listens.started(track(1), duration, clock.at(300));
        listens.paused(clock.at(539));
        listens.playing(clock.at(600));
        assert_eq!(listens.stopped(clock.at(602)), Some(play(track(1), 241)));
    }
}

#[test]
fn paused_time_is_not_heard() {
    let mut clock = clock();
    let mut listens = Listens::default();
    listens.playing(clock.at(0));
    listens.started(track(1), Some(100_000), clock.at(0));
    listens.paused(clock.at(30));
    // An hour paused, then 10 s more: 40 s heard, still below half of 100 s.
    listens.playing(clock.at(3630));
    assert!(listens.stopped(clock.at(3640)).is_none());
}

#[test]
fn pause_and_resume_several_times_writes_once_with_total_heard_time() {
    let mut clock = clock();
    let mut listens = Listens::default();
    listens.playing(clock.at(0));
    listens.started(track(1), Some(60_000), clock.at(0));
    // 20 s heard, paused: below threshold, nothing written.
    listens.paused(clock.at(20));
    // Resumed after 100 s pause, 20 s more (now 40 s >= 30 s), paused again.
    listens.playing(clock.at(120));
    listens.paused(clock.at(140));
    // Repeated pause does nothing.
    listens.paused(clock.at(145));
    // Resumed after 50 s pause, 15 s more (55 s total, including time after threshold).
    listens.playing(clock.at(190));
    assert_eq!(listens.stopped(clock.at(205)), Some(play(track(1), 55)));
    // Stopping again writes nothing.
    assert!(listens.stopped(clock.at(210)).is_none());
}

#[test]
fn seek_is_not_heard_time() {
    // Seeks are never fed to Listens: only actual playback duration counts.
    let mut clock = clock();
    let mut listens = Listens::default();
    listens.playing(clock.at(0));
    listens.started(track(1), Some(200_000), clock.at(0));
    // Even if the user seeks near the end of a 200 s track and finishes it
    // after 10 s of real playback, heard time is 10 s (< 100 s): not a listen.
    assert!(listens.stopped(clock.at(10)).is_none());
}

#[test]
fn sub_second_track_can_write_zero_seconds() {
    let mut clock = clock();
    let mut listens = Listens::default();
    listens.playing(clock.at_ms(0));
    listens.started(track(1), Some(600), clock.at_ms(0));
    // 400 ms >= 300 ms threshold, truncates to 0 whole seconds.
    assert_eq!(listens.stopped(clock.at_ms(400)), Some(play(track(1), 0)));
}

#[test]
fn starting_over_is_two_plays() {
    let mut clock = clock();
    let mut listens = Listens::default();
    listens.playing(clock.at(0));
    listens.started(track(1), Some(20_000), clock.at(0));
    let first = listens.started(track(1), Some(20_000), clock.at(12));
    assert_eq!(first, Some(play(track(1), 12)));
    let second = listens.stopped(clock.at(24));
    assert_eq!(second, Some(play(track(1), 12)));
}

#[test]
fn a_start_while_paused_hears_nothing_until_it_plays() {
    let mut clock = clock();
    let mut listens = Listens::default();
    listens.started(track(1), Some(20_000), clock.at(0));
    listens.playing(clock.at(100));
    // Only 3 s heard (< 10 s).
    assert!(listens.stopped(clock.at(103)).is_none());

    listens.started(track(1), Some(20_000), clock.at(200));
    listens.playing(clock.at(300));
    // 12 s heard (>= 10 s).
    assert_eq!(listens.stopped(clock.at(312)), Some(play(track(1), 12)));
}

#[test]
fn interrupted_time_is_not_heard_and_resumption_keeps_one_play() {
    let mut clock = clock();
    let mut listens = Listens::default();
    listens.playing(clock.at(0));
    listens.started(track(1), Some(20_000), clock.at(0));
    listens.interrupted(true, clock.at(6));
    listens.interrupted(true, clock.at(20));
    listens.interrupted(false, clock.at(100));
    assert_eq!(listens.stopped(clock.at(104)), Some(play(track(1), 10)));
}

#[test]
fn pause_during_interruption_prevents_heard_time_resuming() {
    let mut clock = clock();
    let mut listens = Listens::default();
    listens.playing(clock.at(0));
    listens.started(track(1), Some(20_000), clock.at(0));
    listens.interrupted(true, clock.at(3));
    listens.paused(clock.at(30));
    listens.interrupted(false, clock.at(40));
    assert!(listens.stopped(clock.at(100)).is_none());
}

#[test]
fn start_during_interruption_is_not_heard_until_it_ends() {
    let mut clock = clock();
    let mut listens = Listens::default();
    listens.playing(clock.at(0));
    listens.interrupted(true, clock.at(0));
    listens.started(track(1), Some(20_000), clock.at(10));
    listens.playing(clock.at(20));
    listens.interrupted(false, clock.at(100));
    assert_eq!(listens.stopped(clock.at(112)), Some(play(track(1), 12)));
}

#[test]
fn lost_events_end_the_old_play_at_the_last_read_event() {
    let mut clock = clock();
    let mut listens = Listens::default();
    listens.playing(clock.at(0));
    listens.started(track(1), Some(20_000), clock.at(0));
    listens.paused(clock.at(5));
    listens.playing(clock.at(5));
    // Only 5 s heard up to last read event: below threshold, writes nothing.
    assert!(listens.lagged(clock.at(5)).is_none());
    listens.playing(clock.at(200));
    assert!(listens.stopped(clock.at(203)).is_none());

    // If the play had already reached threshold before the gap, lag writes it.
    listens.playing(clock.at(300));
    listens.started(track(2), Some(20_000), clock.at(300));
    assert_eq!(listens.lagged(clock.at(312)), Some(play(track(2), 12)));
    assert!(listens.stopped(clock.at(400)).is_none());
}
