//! What counts as a listen (ADR 0001, `RecordListen`).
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

    /// End the old play at the last event known to have been read, never
    /// charging an unknown later track or interruption to it.
    pub(crate) fn lagged(&mut self, last_event: Instant) -> Vec<Write> {
        let writes = self.stopped(last_event);
        self.interrupted = false;
        writes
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
mod tests;
