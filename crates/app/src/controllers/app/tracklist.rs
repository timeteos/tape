use tape_player::Command;

use crate::AppError;
use crate::modes::app::AppState;

use super::playback::transport;

pub(crate) async fn activate(state: &AppState, position: usize) -> Result<(), AppError> {
    transport(state, Command::Jump(position)).await
}

pub(crate) async fn clear(state: &AppState) -> Result<(), AppError> {
    transport(state, Command::Clear).await
}

/// Jumping to the head starts the current track over.
pub(crate) async fn restart_current(state: &AppState) -> Result<(), AppError> {
    let guard = state.audio.command_guard().await?;
    let Some(playback) = guard.live().await else {
        return Ok(());
    };
    if let Some(head) = playback.tracklist(|tracklist| tracklist.head()).await {
        playback.command(Command::Jump(head)).await;
        super::playback::publish(state).await?;
    }
    Ok(())
}
