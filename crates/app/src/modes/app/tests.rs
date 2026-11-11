use super::*;
use crate::commands::RuntimeCommand;
use crate::tape::{Session, TapeMode};
use tokio::sync::{mpsc, watch};

#[tokio::test]
async fn ticker_refreshes_only_while_playing_and_never_piles_up() {
    const TICK: Duration = Duration::from_millis(20);
    let player = RuntimeNode::named("test.player", None::<PlayerViewModel>);
    let pending = Arc::new(AtomicBool::new(false));
    let (tx, mut rx) = mpsc::unbounded_channel();
    let (_session_tx, session_rx) = watch::channel(Session {
        generation: 1,
        mode: TapeMode::App,
    });
    let commands = CommandSender::new(tx, session_rx, 1, RuntimeCommand::App);
    let ticker = tokio::spawn(run_playback_ticker(
        player.clone(),
        pending.clone(),
        commands,
        TICK,
    ));

    // Nothing is playing: no refreshes.
    tokio::time::sleep(TICK * 5).await;
    assert!(rx.try_recv().is_err());

    // Playing: one refresh is queued, and no more while it is pending.
    player.publish(Some(PlayerViewModel {
        state: crate::PlaybackState::Playing,
        ..PlayerViewModel::default()
    }));
    tokio::time::sleep(TICK * 5).await;
    let command = rx.try_recv().expect("a refresh should be queued");
    assert!(matches!(
        command.command,
        RuntimeCommand::App(AppCommand::RefreshPlayback)
    ));
    assert!(rx.try_recv().is_err());

    // Once handled, the next tick queues another one.
    pending.store(false, Ordering::Release);
    tokio::time::sleep(TICK * 3).await;
    assert!(rx.try_recv().is_ok());

    ticker.abort();
}
