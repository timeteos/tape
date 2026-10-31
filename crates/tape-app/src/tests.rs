use std::time::Duration;

use tempfile::TempDir;
use tokio::sync::watch;

use crate::{SetupCommand, StateView, StatusViewModel, TapeApp, TapeAppConfig, TapeMode};

pub(crate) fn open_test_app() -> (TempDir, TapeApp) {
    let dir = tempfile::tempdir().unwrap();
    let app = TapeApp::open(TapeAppConfig::new(
        "test-device",
        dir.path().join("tape.db"),
    ))
    .unwrap();
    (dir, app)
}

/// Block the test thread until `receiver` holds a value matching `predicate`.
pub(crate) fn wait_for<T: Clone>(
    mut receiver: watch::Receiver<T>,
    predicate: impl FnMut(&T) -> bool,
) -> T {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap();
    runtime.block_on(async move {
        tokio::time::timeout(Duration::from_secs(10), receiver.wait_for(predicate))
            .await
            .expect("timed out waiting for view update")
            .expect("view channel closed")
            .clone()
    })
}

#[test]
fn dispatch_enqueues_and_controller_reports_errors_in_status() {
    let (_dir, app) = open_test_app();
    let StateView::Setup(setup) = app.view_state() else {
        panic!("a fresh app should start in setup mode");
    };

    // The caller only enqueues; the failure is not returned here...
    setup
        .commands
        .dispatch(SetupCommand::SubmitPairingCode {
            peer_id: "unknown-peer".to_owned(),
            code: "ABC123".to_owned(),
        })
        .unwrap();

    // ...but is published by the controller task into the mode's status.
    let status = wait_for(setup.views.status.updates, |status: &StatusViewModel| {
        status.last_error.is_some()
    });
    assert_eq!(
        status.last_error.as_deref(),
        Some("library is no longer available")
    );
}

#[test]
fn state_transitions_are_observable_from_another_thread() {
    let (_dir, app) = open_test_app();
    let sessions = app.watch_session();
    let initial = app.session();
    assert_eq!(initial.mode, TapeMode::Setup);

    // A transition made by background work (here: another thread) must wake
    // subscribers without anything else having to happen in the UI.
    let background = app.clone();
    std::thread::spawn(move || background.enter_setup())
        .join()
        .unwrap();

    let next = wait_for(sessions, |session| session.generation > initial.generation);
    // Same mode, new session: a frontend must still rebuild its subscriptions.
    assert_eq!(next.mode, TapeMode::Setup);
    assert!(matches!(app.view_state(), StateView::Setup(_)));
}

#[test]
fn commands_from_a_previous_session_are_rejected_even_in_the_same_mode() {
    let (_dir, app) = open_test_app();
    let StateView::Setup(old) = app.view_state() else {
        panic!("a fresh app should start in setup mode");
    };

    app.enter_setup();

    let error = old
        .commands
        .dispatch(SetupCommand::StopLibraryDiscovery)
        .unwrap_err();
    assert!(
        error.message.contains("no longer valid"),
        "{}",
        error.message
    );

    let StateView::Setup(current) = app.view_state() else {
        panic!("expected setup mode");
    };
    current
        .commands
        .dispatch(SetupCommand::StopLibraryDiscovery)
        .unwrap();
}
