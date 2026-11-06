use tape_player::Command;

use crate::AppError;
use crate::modes::app::AppState;

use super::playback::transport;

pub(crate) async fn activate(state: &AppState, position: usize) -> Result<(), AppError> {
    transport(state, Command::Jump(position)).await
}

/// Swaps two upcoming entries; the player ignores positions that are not
/// ahead of the current track.
pub(crate) async fn swap(state: &AppState, a: usize, b: usize) -> Result<(), AppError> {
    transport(state, Command::Swap(a, b)).await
}

/// Plays the `index`-th queued track now.
pub(crate) async fn activate_queued(state: &AppState, index: usize) -> Result<(), AppError> {
    transport(state, Command::JumpAdded(index)).await
}

/// Swaps two queued tracks; the player ignores indexes that do not exist.
pub(crate) async fn swap_queued(state: &AppState, a: usize, b: usize) -> Result<(), AppError> {
    transport(state, Command::SwapAdded(a, b)).await
}

pub(crate) async fn remove_queued(state: &AppState, index: usize) -> Result<(), AppError> {
    transport(state, Command::RemoveAdded(index)).await
}

pub(crate) async fn clear_queue(state: &AppState) -> Result<(), AppError> {
    transport(state, Command::ClearAdded).await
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
