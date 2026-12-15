//! HTTP for the updater, bug reports and telemetry: one client setup, and a
//! way to run a request without blocking the UI or GPUI's executor.

use std::time::Duration;

use crate::updater::cli_version;

/// A client that names Tape and its version, and gives up on a server that
/// does not answer.
pub(crate) fn client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .user_agent(format!(
            "Tape/{} (+https://gitlab.com/timete_OS/tape)",
            cli_version()
        ))
        .connect_timeout(Duration::from_secs(15))
        .read_timeout(Duration::from_secs(30))
        .build()
        .map_err(|error| format!("failed to initialize HTTP client: {error}"))
}

/// Runs `future` to completion on a runtime of its own, on this thread.
pub(crate) fn block_on<F, T>(future: F) -> Result<T, String>
where
    F: std::future::Future<Output = Result<T, String>>,
{
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| format!("failed to start HTTP runtime: {error}"))?;
    runtime.block_on(future)
}

/// Runs blocking network work on a dedicated OS thread (never holding a GPUI
/// background-executor worker across slow network I/O).
pub(crate) async fn run_on_thread<T, F>(work: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, String> + Send + 'static,
{
    let (tx, rx) = tokio::sync::oneshot::channel();
    std::thread::Builder::new()
        .name("tape-http".to_owned())
        .spawn(move || {
            let _ = tx.send(work());
        })
        .map_err(|error| format!("failed to start network thread: {error}"))?;
    rx.await
        .map_err(|_| "network thread exited unexpectedly".to_owned())?
}
