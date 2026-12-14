//! What counts as a listen (ADR 0001, `RecordPlay`).
//!
//! A *play* is one start of a track (the player's `Started`) until another
//! track starts or playback stops. [`Listens`] is fed with what happens and
//! the time it happens, and says what to write. It knows nothing of the
//! catalog or of clocks, so it is tested without waiting. Heard time is kept
//! in memory only and counts time spent playing: pauses, interruptions and
//! seeks are excluded. A play writes one `RecordPlay` when it ends if and
//! only if its heard time reached the threshold.

use std::time::{Duration, Instant};

use tape_core::ops::TrackId;

/// A play is a listen after half its track, or this, whichever is shorter.
const LISTEN_AFTER: Duration = Duration::from_secs(4 * 60);

/// One `RecordPlay` operation to write when a play that became a listen ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Write {
    pub(crate) track: TrackId,
    pub(crate) seconds: u32,
}

struct Play {
    track: TrackId,
    /// Heard time after which the play is a listen.
    threshold: Duration,
    /// Time heard so far, up to `since`.
    heard: Duration,
    /// Since when it is playing; `None` while paused or interrupted.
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
    ) -> Option<Write> {
        let write = self.stopped_playing(now);
        let threshold = duration_ms
            .map(|ms| Duration::from_millis(ms / 2).min(LISTEN_AFTER))
            .unwrap_or(LISTEN_AFTER);
        self.play = Some(Play {
            track,
            threshold,
            heard: Duration::ZERO,
            since: (self.playing && !self.interrupted).then_some(now),
        });
        write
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

    /// Playback is paused: heard time stops accumulating, the play stays in memory.
    pub(crate) fn paused(&mut self, now: Instant) {
        self.playing = false;
        if let Some(play) = &mut self.play {
            play.accumulate(now);
        }
    }

    /// A temporary interruption stops heard time without changing user intent.
    pub(crate) fn interrupted(&mut self, interrupted: bool, now: Instant) {
        if self.interrupted == interrupted {
            return;
        }
        self.interrupted = interrupted;
        let Some(play) = &mut self.play else {
            return;
        };
        if interrupted {
            play.accumulate(now);
        } else if self.playing {
            play.since = Some(now);
        }
    }

    /// End the old play at the last event known to have been read, never
    /// charging an unknown later track or interruption to it.
    pub(crate) fn lagged(&mut self, last_event: Instant) -> Option<Write> {
        let write = self.stopped(last_event);
        self.interrupted = false;
        write
    }

    /// Playback stopped: the play ends.
    pub(crate) fn stopped(&mut self, now: Instant) -> Option<Write> {
        self.playing = false;
        self.stopped_playing(now)
    }

    fn stopped_playing(&mut self, now: Instant) -> Option<Write> {
        self.play.take()?.finish(now)
    }
}

impl Play {
    fn accumulate(&mut self, now: Instant) {
        if let Some(since) = self.since.take() {
            self.heard += now.saturating_duration_since(since);
        }
    }

    fn finish(mut self, now: Instant) -> Option<Write> {
        self.accumulate(now);
        (self.heard >= self.threshold).then(|| Write {
            track: self.track,
            seconds: u32::try_from(self.heard.as_secs()).unwrap_or(u32::MAX),
        })
    }
}

#[cfg(test)]
mod tests;
