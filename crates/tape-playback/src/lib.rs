use tape_core::TrackId;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlaybackCommand {
    Play(TrackId),
    Pause,
    Seek(u64),
    Skip,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlaybackEvent {
    Started(TrackId),
    Paused,
    Finished(TrackId),
}

pub trait AudioOutput {
    fn submit(&mut self, command: PlaybackCommand);
}

#[derive(Debug, Default)]
pub struct PlaybackEngine;

impl PlaybackEngine {
    pub fn new() -> Self {
        Self
    }
}

