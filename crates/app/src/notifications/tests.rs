use super::*;
use tape_notifications::{Error, NotificationFuture};

struct Recorder(tokio::sync::mpsc::UnboundedSender<Notification>);
impl Notifications for Recorder {
    fn permission_status(&self) -> NotificationFuture<'_, Permission> {
        Box::pin(async { Ok(Permission::Granted) })
    }
    fn request_permission(&self) -> NotificationFuture<'_, Permission> {
        panic!("delivery must never prompt for permission")
    }
    fn show(&self, notification: Notification) -> NotificationFuture<'_, ()> {
        Box::pin(async move {
            self.0
                .send(notification)
                .map_err(|e| Error::Platform(e.to_string()))
        })
    }
    fn dismiss(&self, _: String) -> NotificationFuture<'_, ()> {
        Box::pin(async { Ok(()) })
    }
}
fn player(id: u32) -> PlayerViewModel {
    PlayerViewModel {
        track_id: Some(tape_core::TrackId::from(tape_core::ops::TrackId(
            tape_core::ops::OpId {
                device: tape_core::ops::DeviceId(1),
                sequence: id,
            },
        ))),
        title: format!("Track {id}"),
        artist: "Artist".into(),
        state: PlaybackState::Playing,
        ..PlayerViewModel::default()
    }
}
#[tokio::test]
async fn track_changes_replace_and_ticks_pause_and_resume_do_not_notify() {
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let service = Arc::new(AppNotifications::new(
        Arc::new(Recorder(tx)),
        RuntimeNode::named(
            "test.settings",
            DeviceSettings {
                notifications: NotificationPreferences {
                    now_playing: true,
                    ..NotificationPreferences::default()
                },
                ..DeviceSettings::default()
            },
        ),
        Arc::default(),
    ));
    let task = {
        let service = service.clone();
        tokio::spawn(async move { service.run().await })
    };
    let mut track = player(1);
    service.player(Some(&track));
    let first = tokio::time::timeout(Duration::from_secs(1), rx.recv())
        .await
        .unwrap()
        .unwrap();
    for _ in 0..10 {
        track.position.ms += 500;
        track.position.at = Instant::now();
        service.player(Some(&track));
    }
    track.state = PlaybackState::Paused;
    service.player(Some(&track));
    track.state = PlaybackState::Playing;
    service.player(Some(&track));
    tokio::task::yield_now().await;
    assert!(rx.try_recv().is_err());
    service.player(Some(&player(2)));
    let next = tokio::time::timeout(TRACK_INTERVAL * 2, rx.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(first.id, next.id);
    assert!(first.transient);
    assert!(next.transient);
    assert_eq!(next.title, "Track 2");
    task.abort();
}
#[tokio::test]
async fn quick_track_changes_announce_the_newest_once_a_second() {
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let mut settings = DeviceSettings::default();
    settings.notifications.now_playing = true;
    let service = Arc::new(AppNotifications::new(
        Arc::new(Recorder(tx)),
        RuntimeNode::named("test.settings", settings),
        Arc::default(),
    ));
    let task = {
        let service = service.clone();
        tokio::spawn(async move { service.run().await })
    };
    service.player(Some(&player(1)));
    let first = tokio::time::timeout(TRACK_INTERVAL, rx.recv())
        .await
        .unwrap()
        .unwrap();
    let shown = Instant::now();
    assert_eq!(first.title, "Track 1");
    for id in 2..=5 {
        tokio::time::sleep(TRACK_INTERVAL / 10).await;
        service.player(Some(&player(id)));
    }
    let next = tokio::time::timeout(TRACK_INTERVAL * 2, rx.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(next.title, "Track 5");
    assert!(shown.elapsed() >= TRACK_INTERVAL - Duration::from_millis(50));
    tokio::time::sleep(TRACK_INTERVAL / 2).await;
    assert!(rx.try_recv().is_err());
    task.abort();
}
#[tokio::test]
async fn active_window_suppresses_track_changes_without_replaying_them_on_blur() {
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let window_active = Arc::new(AtomicBool::new(false));
    let mut settings = DeviceSettings::default();
    settings.notifications.now_playing = true;
    let service = Arc::new(AppNotifications::new(
        Arc::new(Recorder(tx)),
        RuntimeNode::named("test.settings", settings),
        window_active.clone(),
    ));

    service.player(Some(&player(1)));
    window_active.store(true, Ordering::Relaxed);
    service.player(Some(&player(2)));
    assert_eq!(
        service.pending.borrow()[0]
            .as_ref()
            .and_then(|pending| pending.notification.as_ref())
            .map(|notification| notification.title.as_str()),
        Some("Track 1"),
    );
    service.download_error("Network unavailable".into(), 1);
    let task = {
        let service = service.clone();
        tokio::spawn(async move { service.run().await })
    };
    let download_error = tokio::time::timeout(Duration::from_secs(1), rx.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(download_error.id, DOWNLOAD_ERRORS);
    assert!(!download_error.transient);

    window_active.store(false, Ordering::Relaxed);
    service.player(Some(&player(2)));
    assert_eq!(service.pending.borrow()[0].as_ref().unwrap().revision, 1);
    service.player(Some(&player(3)));
    let next = tokio::time::timeout(Duration::from_secs(1), rx.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(next.title, "Track 3");
    task.abort();
}

#[tokio::test]
async fn pending_notifications_coalesce_and_disabled_categories_are_silent() {
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let settings = RuntimeNode::named("test.settings", DeviceSettings::default());
    settings.update(|current| current.notifications.now_playing = false);
    let service = Arc::new(AppNotifications::new(
        Arc::new(Recorder(tx)),
        settings.clone(),
        Arc::default(),
    ));
    service.player(Some(&player(1)));
    for count in 1..100 {
        service.download_error("Network unavailable".into(), count);
    }
    let task = {
        let service = service.clone();
        tokio::spawn(async move { service.run().await })
    };
    let notification = tokio::time::timeout(Duration::from_secs(1), rx.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(notification.title, "99 tracks could not be downloaded");
    let previous = settings.current().notifications;
    let disabled = NotificationPreferences {
        download_errors: false,
        now_playing: false,
    };
    settings.update(|current| current.notifications = disabled);
    service.clear_disabled(previous, disabled);
    service.download_error("Failed".into(), 1);
    service.player(Some(&player(2)));
    tokio::task::yield_now().await;
    assert!(rx.try_recv().is_err());
    task.abort();
}
#[test]
fn download_alerts_ignore_history_rate_limit_a_batch_and_summarize_at_completion() {
    use tape_transfer::{DownloadState, FailedFile, FileKind};
    let failure = |n: u8| FailedFile {
        blob: tape_core::ops::BlobId([n; 32]),
        kind: FileKind::Audio,
        reason: "Network unavailable".into(),
    };
    let mut state = DownloadState {
        remaining: 10,
        ..DownloadState::default()
    };
    let now = Instant::now();
    let mut alerts = DownloadAlerts::existing(&state);
    state.failures.push(failure(1));
    assert_eq!(
        alerts.observe(&state, now),
        Some(("Network unavailable".into(), 1))
    );
    assert_eq!(alerts.observe(&state, now), None);
    state.failures.extend((2..=5).map(failure));
    assert_eq!(alerts.observe(&state, now + Duration::from_secs(1)), None);
    state.remaining = 0;
    assert_eq!(
        alerts.observe(&state, now + Duration::from_secs(2)),
        Some(("Network unavailable".into(), 5))
    );
    assert_eq!(alerts.observe(&state, now + Duration::from_secs(3)), None);
    assert_eq!(DownloadAlerts::existing(&state).observe(&state, now), None);
    // Dismissed, then a new one.
    state.failures = vec![failure(6)];
    assert!(
        alerts
            .observe(&state, now + Duration::from_secs(4))
            .is_some()
    );
}
#[test]
fn download_alerts_say_nothing_of_covers() {
    use tape_transfer::{DownloadState, FailedFile, FileKind};
    let failure = |n: u8, kind| FailedFile {
        blob: tape_core::ops::BlobId([n; 32]),
        kind,
        reason: "Network unavailable".into(),
    };
    let mut state = DownloadState::default();
    let now = Instant::now();
    let mut alerts = DownloadAlerts::existing(&state);
    state.failures.push(failure(1, FileKind::Artwork));
    assert_eq!(alerts.observe(&state, now), None);
    // A track's audio that fails after it is alerted, and counted alone.
    state.failures.push(failure(2, FileKind::Audio));
    state.failures.push(failure(3, FileKind::Artwork));
    assert_eq!(
        alerts.observe(&state, now + Duration::from_secs(1)),
        Some(("Network unavailable".into(), 1))
    );
}
