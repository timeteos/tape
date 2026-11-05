//! What counts as a listen (docs/operations.md, `RecordListen`).
//!
//! A *play* is one start of a track (the player's `Started`) until another
//! track starts or playback stops. [`Listens`] is fed with what happens and
//! the time it happens, and says what to write. It knows nothing of the
//! catalog or of clocks, so it is tested without waiting. Heard time is the
//! time spent playing: a seek is not fed to it, and so is not heard time.

use std::time::{Duration, Instant};

use tape_core::ops::TrackId;

/// A play is a listen after half its track, or this, whichever is shorter.
const LISTEN_AFTER: Duration = Duration::from_secs(4 * 60);

/// An operation to write.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Write {
    /// `RecordListen`, count 1.
    Listen(TrackId),
    /// `RecordListeningTime`, whole seconds.
    ListeningTime(TrackId, u32),
}

struct Play {
    track: TrackId,
    /// Heard time after which the play is a listen.
    threshold: Duration,
    /// Time heard so far, up to `since`.
    heard: Duration,
    /// Whole seconds of `heard` already written.
    written: Duration,
    listened: bool,
    /// Since when it is playing; `None` while paused.
    since: Option<Instant>,
}

#[derive(Default)]
pub(crate) struct Listens {
    play: Option<Play>,
    /// What the app asked for: playing, or paused or stopped.
    playing: bool,
    interrupted: bool,
}

impl Listens {
    /// `track` started (or started over): the play before it ends, a new
    /// one begins. `duration_ms` is the track's, if known.
    pub(crate) fn started(
        &mut self,
        track: TrackId,
        duration_ms: Option<u64>,
        now: Instant,
    ) -> Vec<Write> {
        let writes = self.stopped_playing(now);
        let threshold = duration_ms
            .map(|ms| Duration::from_millis(ms / 2).min(LISTEN_AFTER))
            .unwrap_or(LISTEN_AFTER);
        self.play = Some(Play {
            track,
            threshold,
            heard: Duration::ZERO,
            written: Duration::ZERO,
            listened: false,
            since: (self.playing && !self.interrupted).then_some(now),
        });
        writes
    }

    /// Playback plays (or goes on after a pause).
    pub(crate) fn playing(&mut self, now: Instant) {
        self.playing = true;
        if let Some(play) = &mut self.play
            && !self.interrupted
        {
            play.since.get_or_insert(now);
        }
    }

    /// Playback is paused: what was heard is written, the play goes on.
    pub(crate) fn paused(&mut self, now: Instant) -> Vec<Write> {
        self.playing = false;
        match &mut self.play {
            Some(play) => {
                let writes = play.flush(now);
                play.since = None;
                writes
            }
            None => Vec::new(),
        }
    }

    /// A temporary interruption stops heard time without changing user intent.
    pub(crate) fn interrupted(&mut self, interrupted: bool, now: Instant) -> Vec<Write> {
        if self.interrupted == interrupted {
            return Vec::new();
        }
        self.interrupted = interrupted;
        let Some(play) = &mut self.play else {
            return Vec::new();
        };
        if interrupted {
            let writes = play.flush(now);
            play.since = None;
            writes
        } else {
            if self.playing {
                play.since = Some(now);
            }
            Vec::new()
        }
    }

    /// Events were lost: discard the uncertain open interval and wait for
    /// a new status or start before counting again. Known heard time stays.
    pub(crate) fn lagged(&mut self) {
        self.playing = false;
        self.interrupted = false;
        if let Some(play) = &mut self.play {
            play.since = None;
        }
    }

    /// Playback stopped: the play ends.
    pub(crate) fn stopped(&mut self, now: Instant) -> Vec<Write> {
        self.playing = false;
        self.stopped_playing(now)
    }

    fn stopped_playing(&mut self, now: Instant) -> Vec<Write> {
        match self.play.take() {
            Some(mut play) => play.flush(now),
            None => Vec::new(),
        }
    }
}

impl Play {
    /// Adds the time heard since `since`, and returns what is new to write.
    fn flush(&mut self, now: Instant) -> Vec<Write> {
        if let Some(since) = self.since {
            self.heard += now.saturating_duration_since(since);
            self.since = Some(now);
        }
        let mut writes = Vec::new();
        if !self.listened && self.heard >= self.threshold {
            self.listened = true;
            writes.push(Write::Listen(self.track));
        }
        let seconds = (self.heard - self.written).as_secs();
        if seconds > 0 {
            self.written += Duration::from_secs(seconds);
            writes.push(Write::ListeningTime(
                self.track,
                u32::try_from(seconds).unwrap_or(u32::MAX),
            ));
        }
        writes
    }
}

#[cfg(test)]
mod tests {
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
    fn lost_events_discard_uncertain_time_without_losing_known_time() {
        let mut clock = clock();
        let mut listens = Listens::default();
        listens.playing(clock.at(0));
        listens.started(track(1), Some(20_000), clock.at(0));
        assert_eq!(
            listens.paused(clock.at(5)),
            vec![Write::ListeningTime(track(1), 5)]
        );
        listens.playing(clock.at(5));
        listens.lagged();
        listens.playing(clock.at(200));
        assert_eq!(
            listens.stopped(clock.at(203)),
            vec![Write::ListeningTime(track(1), 3)]
        );
    }
}
