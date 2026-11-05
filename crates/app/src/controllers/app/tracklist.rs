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
    let Some(playback) = state.audio.live().await else {
        return Ok(());
    };
    if let Some(head) = playback.tracklist(|tracklist| tracklist.head()).await {
        transport(state, Command::Jump(head)).await?;
    }
    Ok(())
}
