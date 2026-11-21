//! Listen accounting from the event stream: what counts as a listen is
//! decided here, and written by a task of its own that does the catalog
//! I/O. (`listens.rs` is the pure `Listens` logic.)
//!
//! Problems (`Missing`/`Failed`/`Error`) write nothing; a task of their own
//! shows them.

#[cfg(test)]
mod tests;

use std::future::Future;
use std::time::Instant;

use tape_player::{PlaybackEvent, PlaybackState, PlayerState};
use tokio::sync::{broadcast, mpsc, watch};

use crate::playback::listens::{Listens, Write};
use crate::state::app::AppState;

/// The watch is consulted only when recovering from a gap, at the next
/// Started. Otherwise accounting follows only the ordered event stream.
#[derive(Default)]
struct Accounting {
    listens: Listens,
    lagged: bool,
    last_event: Option<Instant>,
}

impl Accounting {
    fn event(
        &mut self,
        event: Result<PlaybackEvent, broadcast::error::RecvError>,
        states: &watch::Receiver<PlaybackState>,
        now: Instant,
    ) -> Vec<Write> {
        match event {
            Err(broadcast::error::RecvError::Lagged(_)) => {
                self.lagged = true;
                self.listens.lagged(self.last_event.unwrap_or(now))
            }
            Err(broadcast::error::RecvError::Closed) => Vec::new(),
            Ok(PlaybackEvent::Started { track, duration_ms }) => {
                if self.lagged {
                    let state = states.borrow();
                    self.listens.interrupted(state.interrupted, now);
                    self.status(state.status, now);
                    self.lagged = false;
                }
                self.last_event = Some(now);
                self.listens.started(track, duration_ms, now)
            }
            Ok(_) if self.lagged => Vec::new(),
            Ok(event) => {
                self.last_event = Some(now);
                match event {
                    PlaybackEvent::Status(status) => self.status(status, now),
                    PlaybackEvent::Interrupted(interrupted) => {
                        self.listens.interrupted(interrupted, now)
                    }
                    PlaybackEvent::Missing(_)
                    | PlaybackEvent::Failed { .. }
                    | PlaybackEvent::Error(_) => Vec::new(),
                    PlaybackEvent::Started { .. } => unreachable!(),
                }
            }
        }
    }

    fn status(&mut self, status: PlayerState, now: Instant) -> Vec<Write> {
        match status {
            PlayerState::Playing => {
                self.listens.playing(now);
                Vec::new()
            }
            PlayerState::Paused => self.listens.paused(now),
            PlayerState::Stopped => self.listens.stopped(now),
        }
    }
}

/// Reads the events for accounting. Never waits for catalog I/O. Ends with
/// the event stream, flushing the play.
pub(crate) async fn account_loop(
    mut events: broadcast::Receiver<PlaybackEvent>,
    states: watch::Receiver<PlaybackState>,
    writes: mpsc::UnboundedSender<Write>,
    mut now: impl FnMut() -> Instant,
) {
    let mut accounting = Accounting::default();
    loop {
        let event = events.recv().await;
        let at = now();
        if matches!(event, Err(broadcast::error::RecvError::Closed)) {
            for write in accounting.listens.stopped(at) {
                let _ = writes.send(write);
            }
            return;
        }
        for write in accounting.event(event, &states, at) {
            let _ = writes.send(write);
        }
    }
}

pub(crate) async fn write_accounting<F, Fut>(
    mut writes: mpsc::UnboundedReceiver<Write>,
    mut write: F,
) where
    F: FnMut(Write) -> Fut,
    Fut: Future<Output = ()>,
{
    while let Some(item) = writes.recv().await {
        write(item).await;
    }
}

pub(crate) async fn write_one(state: &AppState, write: Write) {
    let result = match write {
        Write::Listen(track) => state.library.catalog.record_listen(&track.into(), 1).await,
        Write::ListeningTime(track, seconds) => {
            state
                .library
                .catalog
                .record_listening_time(&track.into(), seconds)
                .await
        }
    };
    match result {
        // The home page shows what was played.
        Ok(()) => state.plays_changed(),
        Err(error) => log::warn!("cannot record a listen: {error}"),
    }
}
