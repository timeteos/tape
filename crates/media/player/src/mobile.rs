//! Typed, asynchronous mobile player handle; only the registry owns senders.
use crate::{Command, Player, PlayerEvent, PlayerEvents, Window};
use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicI64, Ordering},
    },
};
#[derive(Debug, uniffi::Error)]
pub enum HostError {
    Failure { reason: String },
}
impl std::fmt::Display for HostError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Failure { reason } => f.write_str(reason),
        }
    }
}
impl std::error::Error for HostError {}
impl From<uniffi::UnexpectedUniFFICallbackError> for HostError {
    fn from(error: uniffi::UnexpectedUniFFICallbackError) -> Self {
        Self::Failure {
            reason: error.to_string(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct WindowItem {
    pub id: u64,
    pub path: String,
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub cover: Option<String>,
    pub duration_ms: Option<u64>,
}
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct PlayerWindow {
    pub seq: u64,
    pub generation: u64,
    pub if_playing: Option<u64>,
    pub current: u64,
    pub items: Vec<WindowItem>,
}
impl From<Window> for PlayerWindow {
    fn from(window: Window) -> Self {
        Self {
            seq: window.seq,
            generation: window.generation,
            if_playing: window.if_playing,
            current: window.current as u64,
            items: window
                .items
                .into_iter()
                .map(|item| WindowItem {
                    id: item.id,
                    path: item.path.to_string_lossy().into_owned(),
                    title: item.title,
                    artist: item.artist,
                    album: item.album,
                    cover: item.cover.map(|path| path.to_string_lossy().into_owned()),
                    duration_ms: item.duration_ms,
                })
                .collect(),
        }
    }
}
#[derive(Clone, Debug, uniffi::Enum)]
pub enum PlayerCommand {
    Play,
    Pause,
    Next,
    Previous,
    Seek { ms: u64 },
    Stop,
}
#[derive(Clone, Debug, uniffi::Enum)]
pub enum NativePlayerEvent {
    Window {
        seq: u64,
        applied: bool,
    },
    Started {
        id: u64,
        generation: u64,
    },
    Ended {
        id: u64,
        generation: u64,
    },
    Failed {
        id: u64,
        generation: u64,
        reason: String,
    },
    Command {
        command: PlayerCommand,
    },
    Interrupted {
        interrupted: bool,
    },
    Closed,
}
#[uniffi::export(with_foreign)]
pub trait PlayerHost: Send + Sync {
    fn create(&self, token: i64) -> Result<(), HostError>;
    fn set_window(&self, token: i64, window: PlayerWindow) -> Result<(), HostError>;
    fn play(&self, token: i64) -> Result<(), HostError>;
    fn pause(&self, token: i64) -> Result<(), HostError>;
    fn seek(&self, token: i64, ms: u64) -> Result<(), HostError>;
    fn stop(&self, token: i64) -> Result<(), HostError>;
    fn release(&self, token: i64) -> Result<(), HostError>;
    fn position(&self, token: i64) -> Result<u64, HostError>;
}
static HOST: OnceLock<Arc<dyn PlayerHost>> = OnceLock::new();
static EVENTS: OnceLock<Mutex<HashMap<i64, PlayerEvents>>> = OnceLock::new();
static NEXT: AtomicI64 = AtomicI64::new(1);
fn events() -> std::sync::MutexGuard<'static, HashMap<i64, PlayerEvents>> {
    EVENTS
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}
fn close(token: i64) {
    events().remove(&token);
}
#[uniffi::export]
pub fn install_player_host(host: Arc<dyn PlayerHost>) {
    let _ = HOST.set(host);
}
#[uniffi::export]
pub fn player_event(token: i64, event: NativePlayerEvent) {
    let event = match event {
        NativePlayerEvent::Window { seq, applied } => PlayerEvent::Window { seq, applied },
        NativePlayerEvent::Started { id, generation } => PlayerEvent::Started { id, generation },
        NativePlayerEvent::Ended { id, generation } => PlayerEvent::Ended { id, generation },
        NativePlayerEvent::Failed {
            id,
            generation,
            reason,
        } => PlayerEvent::Failed {
            id,
            generation,
            reason,
        },
        NativePlayerEvent::Interrupted { interrupted } => PlayerEvent::Interrupted(interrupted),
        NativePlayerEvent::Closed => {
            close(token);
            return;
        }
        NativePlayerEvent::Command { command } => PlayerEvent::Command(match command {
            PlayerCommand::Play => Command::Play,
            PlayerCommand::Pause => Command::Pause,
            PlayerCommand::Next => Command::Next,
            PlayerCommand::Previous => Command::Previous,
            PlayerCommand::Seek { ms } => Command::Seek(ms),
            PlayerCommand::Stop => Command::Stop,
        }),
    };
    if let Some(sender) = events().get(&token) {
        let _ = sender.send(event);
    }
}
pub struct NativePlayer {
    token: i64,
}
impl NativePlayer {
    pub fn new(sender: PlayerEvents) -> Result<Self, String> {
        let host = HOST.get().ok_or("Mobile player host is not installed")?;
        let player = Self {
            token: NEXT.fetch_add(1, Ordering::Relaxed),
        };
        events().insert(player.token, sender);
        player.call(|token| host.create(token))?;
        Ok(player)
    }
    fn call<T>(&self, call: impl FnOnce(i64) -> Result<T, HostError>) -> Result<T, String> {
        call(self.token).map_err(|error| {
            close(self.token);
            error.to_string()
        })
    }
}
impl Player for NativePlayer {
    fn set_window(&mut self, window: Window) {
        let _ = self.call(|t| HOST.get().unwrap().set_window(t, window.into()));
    }
    fn play(&mut self) {
        let _ = self.call(|t| HOST.get().unwrap().play(t));
    }
    fn pause(&mut self) {
        let _ = self.call(|t| HOST.get().unwrap().pause(t));
    }
    fn seek(&mut self, ms: u64) {
        let _ = self.call(|t| HOST.get().unwrap().seek(t, ms.min(i64::MAX as u64)));
    }
    fn stop(&mut self) {
        let _ = self.call(|t| HOST.get().unwrap().stop(t));
    }
    fn position_ms(&self) -> u64 {
        self.call(|t| HOST.get().unwrap().position(t)).unwrap_or(0)
    }
}
impl Drop for NativePlayer {
    fn drop(&mut self) {
        close(self.token);
        let _ = self.call(|t| HOST.get().unwrap().release(t));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Item;
    use tape_core::ops::{DeviceId, OpId, TrackId};

    #[test]
    fn ordered_events_are_token_scoped_and_closed_removes_the_sender() {
        let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel();
        events().insert(-1, sender);
        player_event(
            -2,
            NativePlayerEvent::Started {
                id: 100,
                generation: 7,
            },
        );
        player_event(
            -1,
            NativePlayerEvent::Window {
                seq: 4,
                applied: true,
            },
        );
        player_event(
            -1,
            NativePlayerEvent::Started {
                id: u64::MAX,
                generation: 7,
            },
        );
        assert_eq!(
            receiver.try_recv().unwrap(),
            PlayerEvent::Window {
                seq: 4,
                applied: true
            }
        );
        assert_eq!(
            receiver.try_recv().unwrap(),
            PlayerEvent::Started {
                id: u64::MAX,
                generation: 7
            }
        );
        player_event(-1, NativePlayerEvent::Closed);
        player_event(
            -1,
            NativePlayerEvent::Ended {
                id: u64::MAX,
                generation: 7,
            },
        );
        assert!(receiver.is_closed());
        assert!(receiver.try_recv().is_err());
    }

    #[test]
    fn identities_and_local_metadata_survive_conversion() {
        let record = PlayerWindow::from(Window {
            items: vec![Item {
                id: u64::MAX,
                track: TrackId(OpId::new(DeviceId(1), 1)),
                path: "/local/a\"雪.wav".into(),
                title: "a\"雪".into(),
                artist: "artist".into(),
                album: Some("album".into()),
                cover: Some("/local/cover.jpg".into()),
                duration_ms: Some(1234),
            }],
            current: 0,
            if_playing: Some(u64::MAX),
            generation: u64::MAX,
            seq: 99,
        });
        assert_eq!(record.seq, 99);
        assert_eq!(record.generation, u64::MAX);
        assert_eq!(record.if_playing, Some(u64::MAX));
        let item = &record.items[0];
        assert_eq!(item.id, u64::MAX);
        assert_eq!(item.path, "/local/a\"雪.wav");
        assert_eq!(item.title, "a\"雪");
        assert_eq!(item.artist, "artist");
        assert_eq!(item.album.as_deref(), Some("album"));
        assert_eq!(item.cover.as_deref(), Some("/local/cover.jpg"));
        assert_eq!(item.duration_ms, Some(1234));
    }

    #[test]
    fn empty_window_and_no_condition() {
        let record = PlayerWindow::from(Window {
            items: vec![],
            current: 0,
            if_playing: None,
            generation: 0,
            seq: 1,
        });
        assert_eq!(record.if_playing, None);
        assert!(record.items.is_empty());
    }
}
