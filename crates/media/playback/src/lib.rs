#![allow(async_fn_in_trait)]

use std::fmt;
use std::fs::File;
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::time::{Duration, Instant};

use rodio::{Decoder, DeviceSinkBuilder, MixerDeviceSink, Player};
use tape_core::TrackId;
use tokio::sync::{Mutex, broadcast, watch};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlaybackErrorKind {
    TrackNotFound,
    TrackNotPlayable,
    InvalidQueueIndex,
    NoTrackSelected,
    Catalog,
    AudioBackend,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaybackError {
    pub kind: PlaybackErrorKind,
    pub message: String,
}

impl PlaybackError {
    pub fn new(kind: PlaybackErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }

    pub fn track_not_found(track_id: &TrackId) -> Self {
        Self::new(
            PlaybackErrorKind::TrackNotFound,
            format!("unknown track {}", track_id.0),
        )
    }

    pub fn track_not_playable(track_id: &TrackId, reason: impl Into<String>) -> Self {
        Self::new(
            PlaybackErrorKind::TrackNotPlayable,
            format!(
                "track {} is not playable locally: {}",
                track_id.0,
                reason.into()
            ),
        )
    }

    pub fn audio_backend(message: impl Into<String>) -> Self {
        Self::new(PlaybackErrorKind::AudioBackend, message)
    }
}

impl fmt::Display for PlaybackError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for PlaybackError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResolvedPlaybackSource {
    LocalPath(PathBuf),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedTrack {
    pub track_id: TrackId,
    pub title: String,
    pub artist_name: String,
    pub duration_ms: Option<u64>,
    pub source: ResolvedPlaybackSource,
}

pub trait PlaybackCatalog {
    fn resolve_track_for_playback(
        &self,
        track_id: &TrackId,
    ) -> impl Future<Output = Result<ResolvedTrack, PlaybackError>> + Send;

    fn record_listen_for_playback(
        &self,
        track_id: &TrackId,
        count: u64,
    ) -> impl Future<Output = Result<(), PlaybackError>> + Send;

    fn record_listening_time_for_playback(
        &self,
        track_id: &TrackId,
        seconds: u64,
    ) -> impl Future<Output = Result<(), PlaybackError>> + Send;
}

pub trait AudioBackend: Send {
    fn load(&mut self, track: &ResolvedTrack, start_position_ms: u64) -> Result<(), PlaybackError>;
    fn play(&mut self) -> Result<(), PlaybackError>;
    fn pause(&mut self) -> Result<(), PlaybackError>;
    fn stop(&mut self) -> Result<(), PlaybackError>;
    fn seek(&mut self, position_ms: u64) -> Result<u64, PlaybackError>;
    fn position_ms(&self) -> u64;
    fn is_finished(&self) -> bool;
}

#[derive(Debug, Default)]
pub struct DummyAudioBackend {
    current_track: Option<ResolvedTrack>,
    playback_started_at: Option<Instant>,
    paused_position_ms: u64,
    playing: bool,
}

impl AudioBackend for DummyAudioBackend {
    fn load(&mut self, track: &ResolvedTrack, start_position_ms: u64) -> Result<(), PlaybackError> {
        self.current_track = Some(track.clone());
        self.playback_started_at = None;
        self.paused_position_ms = capped_position(track.duration_ms, start_position_ms);
        self.playing = false;
        Ok(())
    }

    fn play(&mut self) -> Result<(), PlaybackError> {
        if self.current_track.is_none() {
            return Err(PlaybackError::audio_backend(
                "dummy backend cannot play without a loaded track",
            ));
        }

        if !self.playing {
            self.playback_started_at = Some(Instant::now());
            self.playing = true;
        }

        Ok(())
    }

    fn pause(&mut self) -> Result<(), PlaybackError> {
        self.paused_position_ms = self.position_ms();
        self.playback_started_at = None;
        self.playing = false;
        Ok(())
    }

    fn stop(&mut self) -> Result<(), PlaybackError> {
        self.current_track = None;
        self.playback_started_at = None;
        self.paused_position_ms = 0;
        self.playing = false;
        Ok(())
    }

    fn seek(&mut self, position_ms: u64) -> Result<u64, PlaybackError> {
        let duration_ms = self
            .current_track
            .as_ref()
            .and_then(|track| track.duration_ms);
        self.paused_position_ms = capped_position(duration_ms, position_ms);
        self.playback_started_at = self.playing.then_some(Instant::now());
        Ok(self.position_ms())
    }

    fn position_ms(&self) -> u64 {
        let Some(track) = &self.current_track else {
            return 0;
        };

        let base = self.paused_position_ms;
        let position_ms = if self.playing {
            base.saturating_add(
                self.playback_started_at
                    .map(|started_at| {
                        u64::try_from(started_at.elapsed().as_millis()).unwrap_or(u64::MAX)
                    })
                    .unwrap_or(0),
            )
        } else {
            base
        };

        capped_position(track.duration_ms, position_ms)
    }

    fn is_finished(&self) -> bool {
        let Some(track) = &self.current_track else {
            return true;
        };

        track
            .duration_ms
            .is_some_and(|duration_ms| self.position_ms() >= duration_ms)
    }
}

pub struct RodioAudioBackend {
    device_sink: MixerDeviceSink,
    player: Option<Player>,
}

impl RodioAudioBackend {
    pub fn new() -> Result<Self, PlaybackError> {
        let mut device_sink = DeviceSinkBuilder::open_default_sink().map_err(|error| {
            PlaybackError::audio_backend(format!("failed to open default audio output: {error}"))
        })?;
        device_sink.log_on_drop(false);
        Ok(Self {
            device_sink,
            player: None,
        })
    }
}

impl AudioBackend for RodioAudioBackend {
    fn load(&mut self, track: &ResolvedTrack, start_position_ms: u64) -> Result<(), PlaybackError> {
        self.stop()?;

        let path = match &track.source {
            ResolvedPlaybackSource::LocalPath(path) => path,
        };

        let file = File::open(path).map_err(|error| {
            PlaybackError::audio_backend(format!(
                "failed to open audio file {}: {error}",
                path.display()
            ))
        })?;

        let decoder = Decoder::try_from(file).map_err(|error| {
            PlaybackError::audio_backend(format!(
                "failed to decode audio file {}: {error}",
                path.display()
            ))
        })?;

        let player = Player::connect_new(self.device_sink.mixer());
        player.pause();
        player.append(decoder);

        if start_position_ms > 0 {
            player
                .try_seek(Duration::from_millis(start_position_ms))
                .map_err(|error| {
                    PlaybackError::audio_backend(format!(
                        "failed to seek audio file {}: {error}",
                        path.display()
                    ))
                })?;
        }

        self.player = Some(player);
        Ok(())
    }

    fn play(&mut self) -> Result<(), PlaybackError> {
        let Some(player) = &self.player else {
            return Err(PlaybackError::audio_backend(
                "cannot play: no audio player loaded",
            ));
        };

        player.play();
        Ok(())
    }

    fn pause(&mut self) -> Result<(), PlaybackError> {
        if let Some(player) = &self.player {
            player.pause();
        }
        Ok(())
    }

    fn stop(&mut self) -> Result<(), PlaybackError> {
        if let Some(player) = self.player.take() {
            player.stop();
        }
        Ok(())
    }

    fn seek(&mut self, position_ms: u64) -> Result<u64, PlaybackError> {
        let Some(player) = &self.player else {
            return Err(PlaybackError::audio_backend(
                "cannot seek: no audio player loaded",
            ));
        };

        player
            .try_seek(Duration::from_millis(position_ms))
            .map_err(|error| {
                PlaybackError::audio_backend(format!("failed to seek current track: {error}"))
            })?;
        Ok(self.position_ms())
    }

    fn position_ms(&self) -> u64 {
        self.player
            .as_ref()
            .map(|player| u64::try_from(player.get_pos().as_millis()).unwrap_or(u64::MAX))
            .unwrap_or(0)
    }

    fn is_finished(&self) -> bool {
        self.player.as_ref().is_some_and(Player::empty)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PlaybackStatus {
    #[default]
    Stopped,
    Playing,
    Paused,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PlaybackSnapshot {
    pub status: PlaybackStatus,
    pub queue: Vec<TrackId>,
    pub current_index: Option<usize>,
    pub selected_track_id: Option<TrackId>,
    pub current_track: Option<ResolvedTrack>,
    pub position_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlaybackEvent {
    QueueReplaced {
        len: usize,
        current_index: Option<usize>,
    },
    Started {
        track_id: TrackId,
    },
    Resumed {
        track_id: TrackId,
        position_ms: u64,
    },
    Paused {
        track_id: TrackId,
        position_ms: u64,
    },
    Seeked {
        track_id: TrackId,
        position_ms: u64,
    },
    Finished {
        track_id: TrackId,
    },
    Skipped {
        from: TrackId,
        to: Option<TrackId>,
    },
    Stopped {
        track_id: Option<TrackId>,
    },
    MetricsRecorded {
        track_id: TrackId,
        listen_count_delta: u64,
        listening_seconds_delta: u64,
    },
    Error {
        track_id: Option<TrackId>,
        message: String,
    },
}

pub type PlaybackFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;
pub type PlaybackEventStream = broadcast::Receiver<PlaybackEvent>;

pub trait PlaybackService: Send + Sync {
    fn replace_queue<'a>(
        &'a self,
        queue: Vec<TrackId>,
        start_at: Option<usize>,
    ) -> PlaybackFuture<'a, Result<PlaybackSnapshot, PlaybackError>>;

    fn play_track<'a>(
        &'a self,
        track_id: TrackId,
    ) -> PlaybackFuture<'a, Result<PlaybackSnapshot, PlaybackError>>;

    fn play<'a>(&'a self) -> PlaybackFuture<'a, Result<PlaybackSnapshot, PlaybackError>>;

    fn pause<'a>(&'a self) -> PlaybackFuture<'a, Result<PlaybackSnapshot, PlaybackError>>;

    fn seek<'a>(
        &'a self,
        position_ms: u64,
    ) -> PlaybackFuture<'a, Result<PlaybackSnapshot, PlaybackError>>;

    fn stop<'a>(&'a self) -> PlaybackFuture<'a, Result<PlaybackSnapshot, PlaybackError>>;

    fn skip<'a>(&'a self) -> PlaybackFuture<'a, Result<PlaybackSnapshot, PlaybackError>>;

    fn previous<'a>(&'a self) -> PlaybackFuture<'a, Result<PlaybackSnapshot, PlaybackError>>;

    fn snapshot<'a>(&'a self) -> PlaybackFuture<'a, Result<PlaybackSnapshot, PlaybackError>>;

    fn subscribe(&self) -> PlaybackEventStream;
}

pub struct PlaybackEngine<C> {
    catalog: Arc<C>,
    inner: Arc<PlaybackInner>,
}

struct PlaybackInner {
    state: Mutex<PlaybackState>,
    events: broadcast::Sender<PlaybackEvent>,
    snapshots: watch::Sender<PlaybackSnapshot>,
}

struct PlaybackState {
    backend: Box<dyn AudioBackend>,
    queue: Vec<TrackId>,
    current_index: Option<usize>,
    current_track: Option<ResolvedTrack>,
    status: PlaybackStatus,
    position_ms: u64,
    last_reported_position_ms: u64,
    pending_listening_ms: u64,
    listen_recorded_for_current: bool,
}

impl PlaybackState {
    fn new_boxed(backend: Box<dyn AudioBackend>) -> Self {
        Self {
            backend,
            queue: Vec::new(),
            current_index: None,
            current_track: None,
            status: PlaybackStatus::Stopped,
            position_ms: 0,
            last_reported_position_ms: 0,
            pending_listening_ms: 0,
            listen_recorded_for_current: false,
        }
    }

    fn snapshot(&self) -> PlaybackSnapshot {
        PlaybackSnapshot {
            status: self.status,
            queue: self.queue.clone(),
            current_index: self.current_index,
            selected_track_id: self.selected_track_id().cloned(),
            current_track: self.current_track.clone(),
            position_ms: self.position_ms,
        }
    }

    fn selected_track_id(&self) -> Option<&TrackId> {
        self.current_index.and_then(|index| self.queue.get(index))
    }

    fn track_is_loaded(&self) -> bool {
        self.current_track
            .as_ref()
            .zip(self.selected_track_id())
            .is_some_and(|(current_track, selected_track_id)| {
                current_track.track_id == *selected_track_id
            })
    }

    fn clear_current_track_runtime(&mut self) {
        self.current_track = None;
        self.position_ms = 0;
        self.last_reported_position_ms = 0;
        self.pending_listening_ms = 0;
        self.listen_recorded_for_current = false;
    }
}

impl<C> PlaybackEngine<C>
where
    C: PlaybackCatalog + Send + Sync + 'static,
{
    pub fn new(catalog: Arc<C>) -> Result<Self, PlaybackError> {
        Ok(Self::with_backend(catalog, RodioAudioBackend::new()?))
    }

    pub fn with_backend(catalog: Arc<C>, backend: impl AudioBackend + 'static) -> Self {
        Self::with_boxed_backend(catalog, Box::new(backend))
    }

    pub fn with_boxed_backend(catalog: Arc<C>, backend: Box<dyn AudioBackend>) -> Self {
        let initial_snapshot = PlaybackSnapshot::default();
        let (events, _) = broadcast::channel(128);
        let (snapshots, _) = watch::channel(initial_snapshot);

        Self {
            catalog,
            inner: Arc::new(PlaybackInner {
                state: Mutex::new(PlaybackState::new_boxed(backend)),
                events,
                snapshots,
            }),
        }
    }

    pub fn subscribe_events(&self) -> broadcast::Receiver<PlaybackEvent> {
        self.inner.events.subscribe()
    }

    pub fn subscribe_snapshot(&self) -> watch::Receiver<PlaybackSnapshot> {
        self.inner.snapshots.subscribe()
    }

    pub async fn replace_queue(
        &self,
        queue: Vec<TrackId>,
        start_at: Option<usize>,
    ) -> Result<PlaybackSnapshot, PlaybackError> {
        let mut state = self.inner.state.lock().await;
        self.refresh_locked(&mut state).await?;

        if let Some(start_at) = start_at {
            if start_at >= queue.len() {
                return Err(PlaybackError::new(
                    PlaybackErrorKind::InvalidQueueIndex,
                    format!(
                        "queue index {start_at} is out of bounds for {} tracks",
                        queue.len()
                    ),
                ));
            }
        }

        state.backend.stop()?;
        state.queue = queue;
        state.current_index = start_at.or_else(|| (!state.queue.is_empty()).then_some(0));
        state.status = PlaybackStatus::Stopped;
        state.clear_current_track_runtime();

        self.emit(PlaybackEvent::QueueReplaced {
            len: state.queue.len(),
            current_index: state.current_index,
        });

        Ok(self.publish_snapshot_locked(&state))
    }

    pub async fn play_track(
        &self,
        track_id: impl Into<TrackId>,
    ) -> Result<PlaybackSnapshot, PlaybackError> {
        let mut state = self.inner.state.lock().await;
        let track_id = track_id.into();

        state.backend.stop()?;
        state.queue = vec![track_id];
        state.current_index = Some(0);
        state.status = PlaybackStatus::Stopped;
        state.clear_current_track_runtime();

        self.emit(PlaybackEvent::QueueReplaced {
            len: 1,
            current_index: Some(0),
        });

        self.start_selected_track_locked(&mut state).await?;
        Ok(self.publish_snapshot_locked(&state))
    }

    pub async fn play(&self) -> Result<PlaybackSnapshot, PlaybackError> {
        let mut state = self.inner.state.lock().await;
        self.refresh_locked(&mut state).await?;

        match state.status {
            PlaybackStatus::Playing => {}
            PlaybackStatus::Paused => {
                let track_id = state.selected_track_id().cloned().ok_or_else(|| {
                    PlaybackError::new(
                        PlaybackErrorKind::NoTrackSelected,
                        "cannot resume playback without a selected track",
                    )
                })?;
                state.backend.play()?;
                state.status = PlaybackStatus::Playing;
                self.emit(PlaybackEvent::Resumed {
                    track_id,
                    position_ms: state.position_ms,
                });
            }
            PlaybackStatus::Stopped => {
                if state.current_index.is_none() && !state.queue.is_empty() {
                    state.current_index = Some(0);
                }
                self.start_selected_track_locked(&mut state).await?;
            }
        }

        Ok(self.publish_snapshot_locked(&state))
    }

    pub async fn pause(&self) -> Result<PlaybackSnapshot, PlaybackError> {
        let mut state = self.inner.state.lock().await;
        self.refresh_locked(&mut state).await?;

        if state.status == PlaybackStatus::Playing {
            let track_id = state.selected_track_id().cloned().ok_or_else(|| {
                PlaybackError::new(
                    PlaybackErrorKind::NoTrackSelected,
                    "cannot pause playback without a selected track",
                )
            })?;
            state.backend.pause()?;
            self.refresh_position_locked(&mut state);
            self.flush_pending_metrics_locked(&mut state).await?;
            state.status = PlaybackStatus::Paused;
            self.emit(PlaybackEvent::Paused {
                track_id,
                position_ms: state.position_ms,
            });
        }

        Ok(self.publish_snapshot_locked(&state))
    }

    pub async fn stop(&self) -> Result<PlaybackSnapshot, PlaybackError> {
        let mut state = self.inner.state.lock().await;
        self.refresh_locked(&mut state).await?;

        let stopped_track = state.selected_track_id().cloned();
        state.backend.stop()?;
        self.refresh_position_locked(&mut state);
        self.flush_pending_metrics_locked(&mut state).await?;
        state.status = PlaybackStatus::Stopped;
        state.clear_current_track_runtime();
        self.emit(PlaybackEvent::Stopped {
            track_id: stopped_track,
        });

        Ok(self.publish_snapshot_locked(&state))
    }

    pub async fn seek(&self, position_ms: u64) -> Result<PlaybackSnapshot, PlaybackError> {
        let mut state = self.inner.state.lock().await;
        self.refresh_locked(&mut state).await?;
        self.ensure_selected_track_loaded_locked(&mut state).await?;

        let track_id = state.selected_track_id().cloned().ok_or_else(|| {
            PlaybackError::new(PlaybackErrorKind::NoTrackSelected, "no track selected")
        })?;

        self.flush_pending_metrics_locked(&mut state).await?;
        let actual_position_ms = state.backend.seek(position_ms)?;
        state.position_ms = actual_position_ms;
        state.last_reported_position_ms = actual_position_ms;

        self.emit(PlaybackEvent::Seeked {
            track_id,
            position_ms: actual_position_ms,
        });

        Ok(self.publish_snapshot_locked(&state))
    }

    pub async fn skip(&self) -> Result<PlaybackSnapshot, PlaybackError> {
        let mut state = self.inner.state.lock().await;
        self.refresh_locked(&mut state).await?;

        let Some(from) = state.selected_track_id().cloned() else {
            return Ok(self.publish_snapshot_locked(&state));
        };

        self.flush_pending_metrics_locked(&mut state).await?;
        state.backend.stop()?;

        let next_index = state.current_index.and_then(|current_index| {
            (current_index + 1 < state.queue.len()).then_some(current_index + 1)
        });

        state.current_index = next_index;
        state.status = PlaybackStatus::Stopped;
        state.clear_current_track_runtime();

        let next_track = next_index.and_then(|index| state.queue.get(index).cloned());
        self.emit(PlaybackEvent::Skipped {
            from,
            to: next_track.clone(),
        });

        if next_track.is_some() {
            self.start_selected_track_locked(&mut state).await?;
        }

        Ok(self.publish_snapshot_locked(&state))
    }

    pub async fn previous(&self) -> Result<PlaybackSnapshot, PlaybackError> {
        let mut state = self.inner.state.lock().await;
        self.refresh_locked(&mut state).await?;

        let Some(current_index) = state.current_index else {
            return Ok(self.publish_snapshot_locked(&state));
        };

        let Some(from) = state.selected_track_id().cloned() else {
            return Ok(self.publish_snapshot_locked(&state));
        };

        self.flush_pending_metrics_locked(&mut state).await?;
        state.backend.stop()?;

        let previous_index = current_index.saturating_sub(1);
        state.current_index = Some(previous_index);
        state.status = PlaybackStatus::Stopped;
        state.clear_current_track_runtime();

        let to = state.selected_track_id().cloned();
        self.emit(PlaybackEvent::Skipped { from, to });
        self.start_selected_track_locked(&mut state).await?;

        Ok(self.publish_snapshot_locked(&state))
    }

    pub async fn snapshot(&self) -> Result<PlaybackSnapshot, PlaybackError> {
        let mut state = self.inner.state.lock().await;
        self.refresh_locked(&mut state).await?;
        Ok(self.publish_snapshot_locked(&state))
    }

    async fn refresh_locked(&self, state: &mut PlaybackState) -> Result<(), PlaybackError> {
        loop {
            self.refresh_position_locked(state);
            self.flush_pending_metrics_locked(state).await?;

            let finished = state.current_track.as_ref().is_some_and(|track| {
                state.backend.is_finished()
                    || track
                        .duration_ms
                        .is_some_and(|duration_ms| state.position_ms >= duration_ms)
            });

            if !finished {
                return Ok(());
            }

            let finished_track_id = state
                .current_track
                .as_ref()
                .map(|track| track.track_id.clone())
                .ok_or_else(|| {
                    PlaybackError::new(
                        PlaybackErrorKind::NoTrackSelected,
                        "playback state is inconsistent: missing current track",
                    )
                })?;

            self.emit(PlaybackEvent::Finished {
                track_id: finished_track_id,
            });

            state.backend.stop()?;

            let next_index = state.current_index.and_then(|current_index| {
                (current_index + 1 < state.queue.len()).then_some(current_index + 1)
            });

            state.current_index = next_index;
            state.status = PlaybackStatus::Stopped;
            state.clear_current_track_runtime();

            if next_index.is_some() {
                self.start_selected_track_locked(state).await?;
                continue;
            }

            self.emit(PlaybackEvent::Stopped { track_id: None });
            return Ok(());
        }
    }

    fn refresh_position_locked(&self, state: &mut PlaybackState) {
        if state.current_track.is_none() {
            state.position_ms = 0;
            state.last_reported_position_ms = 0;
            return;
        }

        let position_ms = state.backend.position_ms();
        let delta_ms = position_ms.saturating_sub(state.last_reported_position_ms);

        state.position_ms = position_ms;
        state.last_reported_position_ms = position_ms;

        if state.status == PlaybackStatus::Playing {
            state.pending_listening_ms = state.pending_listening_ms.saturating_add(delta_ms);
        }
    }

    async fn start_selected_track_locked(
        &self,
        state: &mut PlaybackState,
    ) -> Result<(), PlaybackError> {
        self.ensure_selected_track_loaded_locked(state).await?;

        let track_id = state
            .current_track
            .as_ref()
            .map(|track| track.track_id.clone())
            .ok_or_else(|| {
                PlaybackError::new(PlaybackErrorKind::NoTrackSelected, "no track selected")
            })?;

        state.backend.play()?;
        state.status = PlaybackStatus::Playing;
        state.position_ms = state.backend.position_ms();
        state.last_reported_position_ms = state.position_ms;

        if !state.listen_recorded_for_current {
            self.catalog
                .record_listen_for_playback(&track_id, 1)
                .await
                .map_err(|error| self.emit_error(Some(track_id.clone()), error))?;
            state.listen_recorded_for_current = true;
            self.emit(PlaybackEvent::MetricsRecorded {
                track_id: track_id.clone(),
                listen_count_delta: 1,
                listening_seconds_delta: 0,
            });
        }

        self.emit(PlaybackEvent::Started { track_id });
        Ok(())
    }

    async fn ensure_selected_track_loaded_locked(
        &self,
        state: &mut PlaybackState,
    ) -> Result<(), PlaybackError> {
        let selected_track_id = state.selected_track_id().cloned().ok_or_else(|| {
            PlaybackError::new(PlaybackErrorKind::NoTrackSelected, "no track selected")
        })?;

        if state.track_is_loaded() {
            return Ok(());
        }

        let resolved = self
            .catalog
            .resolve_track_for_playback(&selected_track_id)
            .await
            .map_err(|error| self.emit_error(Some(selected_track_id.clone()), error))?;

        state
            .backend
            .load(&resolved, 0)
            .map_err(|error| self.emit_error(Some(selected_track_id.clone()), error))?;
        state.current_track = Some(resolved);
        state.position_ms = 0;
        state.last_reported_position_ms = 0;
        state.pending_listening_ms = 0;
        state.listen_recorded_for_current = false;
        Ok(())
    }

    async fn flush_pending_metrics_locked(
        &self,
        state: &mut PlaybackState,
    ) -> Result<(), PlaybackError> {
        let Some(track_id) = state
            .current_track
            .as_ref()
            .map(|track| track.track_id.clone())
        else {
            state.pending_listening_ms = 0;
            return Ok(());
        };

        let listening_seconds_delta = state.pending_listening_ms / 1_000;
        state.pending_listening_ms %= 1_000;

        if listening_seconds_delta == 0 {
            return Ok(());
        }

        self.catalog
            .record_listening_time_for_playback(&track_id, listening_seconds_delta)
            .await
            .map_err(|error| self.emit_error(Some(track_id.clone()), error))?;

        self.emit(PlaybackEvent::MetricsRecorded {
            track_id,
            listen_count_delta: 0,
            listening_seconds_delta,
        });

        Ok(())
    }

    fn publish_snapshot_locked(&self, state: &PlaybackState) -> PlaybackSnapshot {
        let snapshot = state.snapshot();
        let _ = self.inner.snapshots.send(snapshot.clone());
        snapshot
    }

    fn emit(&self, event: PlaybackEvent) {
        let _ = self.inner.events.send(event);
    }

    fn emit_error(&self, track_id: Option<TrackId>, error: PlaybackError) -> PlaybackError {
        self.emit(PlaybackEvent::Error {
            track_id,
            message: error.message.clone(),
        });
        error
    }
}

impl<C> PlaybackService for PlaybackEngine<C>
where
    C: PlaybackCatalog + Send + Sync + 'static,
{
    fn replace_queue<'a>(
        &'a self,
        queue: Vec<TrackId>,
        start_at: Option<usize>,
    ) -> PlaybackFuture<'a, Result<PlaybackSnapshot, PlaybackError>> {
        Box::pin(async move { PlaybackEngine::replace_queue(self, queue, start_at).await })
    }

    fn play_track<'a>(
        &'a self,
        track_id: TrackId,
    ) -> PlaybackFuture<'a, Result<PlaybackSnapshot, PlaybackError>> {
        Box::pin(async move { PlaybackEngine::play_track(self, track_id).await })
    }

    fn play<'a>(&'a self) -> PlaybackFuture<'a, Result<PlaybackSnapshot, PlaybackError>> {
        Box::pin(async move { PlaybackEngine::play(self).await })
    }

    fn pause<'a>(&'a self) -> PlaybackFuture<'a, Result<PlaybackSnapshot, PlaybackError>> {
        Box::pin(async move { PlaybackEngine::pause(self).await })
    }

    fn seek<'a>(
        &'a self,
        position_ms: u64,
    ) -> PlaybackFuture<'a, Result<PlaybackSnapshot, PlaybackError>> {
        Box::pin(async move { PlaybackEngine::seek(self, position_ms).await })
    }

    fn stop<'a>(&'a self) -> PlaybackFuture<'a, Result<PlaybackSnapshot, PlaybackError>> {
        Box::pin(async move { PlaybackEngine::stop(self).await })
    }

    fn skip<'a>(&'a self) -> PlaybackFuture<'a, Result<PlaybackSnapshot, PlaybackError>> {
        Box::pin(async move { PlaybackEngine::skip(self).await })
    }

    fn previous<'a>(&'a self) -> PlaybackFuture<'a, Result<PlaybackSnapshot, PlaybackError>> {
        Box::pin(async move { PlaybackEngine::previous(self).await })
    }

    fn snapshot<'a>(&'a self) -> PlaybackFuture<'a, Result<PlaybackSnapshot, PlaybackError>> {
        Box::pin(async move { PlaybackEngine::snapshot(self).await })
    }

    fn subscribe(&self) -> PlaybackEventStream {
        self.subscribe_events()
    }
}

fn capped_position(duration_ms: Option<u64>, position_ms: u64) -> u64 {
    duration_ms
        .map(|duration_ms| position_ms.min(duration_ms))
        .unwrap_or(position_ms)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::path::PathBuf;
    use std::sync::Mutex;

    use super::*;

    #[derive(Default)]
    struct FakeCatalog {
        tracks: BTreeMap<TrackId, ResolvedTrack>,
        listens: Mutex<Vec<(TrackId, u64)>>,
        listening_time: Mutex<Vec<(TrackId, u64)>>,
    }

    impl FakeCatalog {
        fn with_track(mut self, track: ResolvedTrack) -> Self {
            self.tracks.insert(track.track_id.clone(), track);
            self
        }

        fn listens_for(&self, track_id: &str) -> u64 {
            self.listens
                .lock()
                .unwrap()
                .iter()
                .filter(|(candidate, _)| candidate.0 == track_id)
                .map(|(_, count)| *count)
                .sum()
        }

        fn listening_seconds_for(&self, track_id: &str) -> u64 {
            self.listening_time
                .lock()
                .unwrap()
                .iter()
                .filter(|(candidate, _)| candidate.0 == track_id)
                .map(|(_, seconds)| *seconds)
                .sum()
        }
    }

    impl PlaybackCatalog for FakeCatalog {
        async fn resolve_track_for_playback(
            &self,
            track_id: &TrackId,
        ) -> Result<ResolvedTrack, PlaybackError> {
            self.tracks
                .get(track_id)
                .cloned()
                .ok_or_else(|| PlaybackError::track_not_found(track_id))
        }

        async fn record_listen_for_playback(
            &self,
            track_id: &TrackId,
            count: u64,
        ) -> Result<(), PlaybackError> {
            self.listens.lock().unwrap().push((track_id.clone(), count));
            Ok(())
        }

        async fn record_listening_time_for_playback(
            &self,
            track_id: &TrackId,
            seconds: u64,
        ) -> Result<(), PlaybackError> {
            self.listening_time
                .lock()
                .unwrap()
                .push((track_id.clone(), seconds));
            Ok(())
        }
    }

    fn fake_track(track_id: &str, duration_ms: u64) -> ResolvedTrack {
        ResolvedTrack {
            track_id: TrackId::from(track_id),
            title: format!("Title {track_id}"),
            artist_name: "Artist".to_owned(),
            duration_ms: Some(duration_ms),
            source: ResolvedPlaybackSource::LocalPath(PathBuf::from(format!(
                "/music/{track_id}.flac"
            ))),
        }
    }

    #[tokio::test]
    async fn play_pause_and_seek_update_session_and_metrics() {
        let catalog = Arc::new(FakeCatalog::default().with_track(fake_track("track-1", 10_000)));
        let player = PlaybackEngine::with_backend(catalog.clone(), DummyAudioBackend::default());

        let started = player.play_track("track-1").await.unwrap();
        assert_eq!(started.status, PlaybackStatus::Playing);
        assert_eq!(started.selected_track_id, Some(TrackId::from("track-1")));

        tokio::time::sleep(Duration::from_millis(1_050)).await;
        let paused = player.pause().await.unwrap();
        assert_eq!(paused.status, PlaybackStatus::Paused);
        assert!(paused.position_ms >= 1_000);
        assert_eq!(catalog.listens_for("track-1"), 1);
        assert_eq!(catalog.listening_seconds_for("track-1"), 1);

        let seeked = player.seek(4_200).await.unwrap();
        assert_eq!(seeked.position_ms, 4_200);
    }

    #[tokio::test]
    async fn finishing_a_track_advances_to_the_next_one() {
        let catalog = Arc::new(
            FakeCatalog::default()
                .with_track(fake_track("track-1", 120))
                .with_track(fake_track("track-2", 120)),
        );
        let player = PlaybackEngine::with_backend(catalog.clone(), DummyAudioBackend::default());

        player
            .replace_queue(
                vec![TrackId::from("track-1"), TrackId::from("track-2")],
                Some(0),
            )
            .await
            .unwrap();
        player.play().await.unwrap();

        tokio::time::sleep(Duration::from_millis(180)).await;
        let snapshot = player.snapshot().await.unwrap();

        assert_eq!(snapshot.status, PlaybackStatus::Playing);
        assert_eq!(snapshot.selected_track_id, Some(TrackId::from("track-2")));
        assert_eq!(catalog.listens_for("track-1"), 1);
        assert_eq!(catalog.listens_for("track-2"), 1);
    }

    #[tokio::test]
    async fn skip_jumps_to_next_track() {
        let catalog = Arc::new(
            FakeCatalog::default()
                .with_track(fake_track("track-1", 10_000))
                .with_track(fake_track("track-2", 10_000)),
        );
        let player = PlaybackEngine::with_backend(catalog, DummyAudioBackend::default());

        player
            .replace_queue(
                vec![TrackId::from("track-1"), TrackId::from("track-2")],
                Some(0),
            )
            .await
            .unwrap();
        player.play().await.unwrap();
        let snapshot = player.skip().await.unwrap();

        assert_eq!(snapshot.status, PlaybackStatus::Playing);
        assert_eq!(snapshot.selected_track_id, Some(TrackId::from("track-2")));
    }

    #[tokio::test]
    async fn previous_jumps_to_previous_track() {
        let catalog = Arc::new(
            FakeCatalog::default()
                .with_track(fake_track("track-1", 10_000))
                .with_track(fake_track("track-2", 10_000)),
        );
        let player = PlaybackEngine::with_backend(catalog, DummyAudioBackend::default());

        player
            .replace_queue(
                vec![TrackId::from("track-1"), TrackId::from("track-2")],
                Some(1),
            )
            .await
            .unwrap();
        player.play().await.unwrap();
        let snapshot = player.previous().await.unwrap();

        assert_eq!(snapshot.status, PlaybackStatus::Playing);
        assert_eq!(snapshot.selected_track_id, Some(TrackId::from("track-1")));
    }

    #[tokio::test]
    async fn unknown_track_is_reported_as_an_error() {
        let catalog = Arc::new(FakeCatalog::default());
        let player = PlaybackEngine::with_backend(catalog, DummyAudioBackend::default());

        let error = player.play_track("missing").await.unwrap_err();
        assert_eq!(error.kind, PlaybackErrorKind::TrackNotFound);
    }
}
