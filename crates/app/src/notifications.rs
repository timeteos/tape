//! App policy for local OS notifications. No network messages or catalog ops.
use crate::{AppResult, PlaybackState, PlayerViewModel};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicU64, Ordering},
};
use std::time::{Duration, Instant};
use tape_notifications::{Notification, Notifications, Permission};
use tokio::sync::watch;

const NOW_PLAYING: &str = "tape.now-playing";
const DOWNLOAD_ERRORS: &str = "tape.download-errors";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NotificationPreferences {
    pub download_errors: bool,
    pub now_playing: bool,
}
impl Default for NotificationPreferences {
    fn default() -> Self {
        Self {
            download_errors: true,
            now_playing: false,
        }
    }
}

#[derive(Clone, Debug)]
struct Pending {
    revision: u64,
    notification: Option<Notification>,
}

pub(crate) struct AppNotifications {
    pub(crate) backend: Arc<dyn Notifications>,
    preferences: Mutex<NotificationPreferences>,
    track: Mutex<Option<tape_core::TrackId>>,
    requesting_permission: AtomicBool,
    refreshing_permission: AtomicBool,
    permission_generation: AtomicU64,
    // One replaceable slot per category: bounded memory even if an OS call stalls.
    pending: watch::Sender<[Option<Pending>; 2]>,
}
impl AppNotifications {
    pub(crate) fn new(
        backend: Arc<dyn Notifications>,
        preferences: NotificationPreferences,
    ) -> Self {
        Self {
            backend,
            preferences: Mutex::new(preferences),
            track: Mutex::new(None),
            requesting_permission: AtomicBool::new(false),
            refreshing_permission: AtomicBool::new(false),
            permission_generation: AtomicU64::new(0),
            pending: watch::channel([None, None]).0,
        }
    }
    pub(crate) fn preferences(&self) -> NotificationPreferences {
        *self.preferences.lock().unwrap_or_else(|e| e.into_inner())
    }
    pub(crate) fn set_preferences(&self, preferences: NotificationPreferences) {
        *self.preferences.lock().unwrap_or_else(|e| e.into_inner()) = preferences;
        if !preferences.now_playing {
            self.dismiss(0);
        }
        if !preferences.download_errors {
            self.dismiss(1);
        }
    }
    fn enqueue(&self, index: usize, notification: Notification) {
        self.pending.send_modify(|pending| {
            let revision = pending[index]
                .as_ref()
                .map_or(1, |previous| previous.revision.wrapping_add(1));
            pending[index] = Some(Pending {
                revision,
                notification: Some(notification),
            });
        });
    }
    fn dismiss(&self, index: usize) {
        self.pending.send_modify(|pending| {
            let revision = pending[index]
                .as_ref()
                .map_or(1, |previous| previous.revision.wrapping_add(1));
            pending[index] = Some(Pending {
                revision,
                notification: None,
            });
        });
    }
    pub(crate) fn player(&self, player: Option<&PlayerViewModel>) {
        let mut previous = self.track.lock().unwrap_or_else(|e| e.into_inner());
        let Some(player) = player.filter(|p| p.state != PlaybackState::Stopped) else {
            *previous = None;
            return;
        };
        // Pausing or resuming and the 500ms position ticker are not track changes.
        if player.state != PlaybackState::Playing
            || player.track_id.is_none()
            || *previous == player.track_id
        {
            return;
        }
        *previous = player.track_id.clone();
        if self.preferences().now_playing {
            self.enqueue(
                0,
                Notification {
                    id: NOW_PLAYING.into(),
                    title: player.title.clone(),
                    body: player.artist.clone(),
                    image: player.artwork_path.clone(),
                },
            );
        }
    }
    pub(crate) fn download_error(&self, reason: String, count: usize) {
        if self.preferences().download_errors {
            self.enqueue(
                1,
                Notification {
                    id: DOWNLOAD_ERRORS.into(),
                    title: if count == 1 {
                        "Download failed".into()
                    } else {
                        // Files, not tracks: a track's cover counts too.
                        format!("{count} files could not be downloaded")
                    },
                    body: reason,
                    image: None,
                },
            );
        }
    }
    pub(crate) async fn run(&self) {
        let mut pending = self.pending.subscribe();
        let mut sent = [0, 0];
        loop {
            let current = pending.borrow_and_update().clone();
            for (index, item) in current.into_iter().enumerate() {
                let Some(item) = item.filter(|item| item.revision != sent[index]) else {
                    continue;
                };
                sent[index] = item.revision;
                let preferences = self.preferences();
                if item.notification.is_some()
                    && !(if index == 0 {
                        preferences.now_playing
                    } else {
                        preferences.download_errors
                    })
                {
                    continue;
                }
                // Delivery problems are diagnostics, never another user notification.
                let delivery = match item.notification {
                    Some(notification) => self.backend.show(notification),
                    None => self.backend.dismiss(if index == 0 {
                        NOW_PLAYING.into()
                    } else {
                        DOWNLOAD_ERRORS.into()
                    }),
                };
                match tokio::time::timeout(Duration::from_secs(5), delivery).await {
                    Ok(Ok(())) => {}
                    Ok(Err(error)) => eprintln!("[tape-app] notification unavailable: {error}"),
                    Err(_) => eprintln!("[tape-app] notification delivery timed out"),
                }
            }
            if pending.changed().await.is_err() {
                break;
            }
        }
    }
}

/// New failures are alerted at most once per five seconds while files
/// remain, and always summarized when none remains. Progress ticks never
/// repeat alerts. The count is that of the failures listed (capped).
#[derive(Default)]
pub(crate) struct DownloadAlerts {
    /// The file of the latest failure alerted, and how many were listed then.
    notified: Option<(tape_core::ops::BlobId, usize)>,
    last: Option<Instant>,
}
impl DownloadAlerts {
    pub(crate) fn existing(state: &tape_transfer::DownloadState) -> Self {
        Self {
            notified: Self::key(state),
            last: None,
        }
    }
    fn key(state: &tape_transfer::DownloadState) -> Option<(tape_core::ops::BlobId, usize)> {
        Some((state.failures.last()?.blob, state.failures.len()))
    }
    pub(crate) fn observe(
        &mut self,
        state: &tape_transfer::DownloadState,
        now: Instant,
    ) -> Option<(String, usize)> {
        let key = Self::key(state);
        if key.is_none() || key == self.notified {
            return None;
        }
        if !state.is_idle()
            && self
                .last
                .is_some_and(|last| now.duration_since(last) < Duration::from_secs(5))
        {
            return None;
        }
        self.notified = key;
        self.last = Some(now);
        let latest = state.failures.last()?;
        Some((latest.reason.clone(), state.failures.len()))
    }
}

pub(crate) async fn set_preferences(
    state: &crate::modes::app::AppState,
    download_errors: Option<bool>,
    now_playing: Option<bool>,
) -> AppResult<()> {
    let current = state.notifications.preferences();
    let preferences = NotificationPreferences {
        download_errors: download_errors.unwrap_or(current.download_errors),
        now_playing: now_playing.unwrap_or(current.now_playing),
    };
    state
        .network
        .config_store
        .set_notification_preferences(preferences)
        .await?;
    state.notifications.set_preferences(preferences);
    state.update_status(|status| status.notification_preferences = preferences);
    Ok(())
}
// The OS dialog can stay open indefinitely. Neither the request nor a status
// query belongs on the serial command queue. Guards reset even on task abort.
struct PermissionGuard<'a>(&'a AtomicBool);
impl Drop for PermissionGuard<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}
pub(crate) fn request_permission(state: &crate::modes::app::AppState) -> AppResult<()> {
    if state
        .notifications
        .requesting_permission
        .swap(true, Ordering::AcqRel)
    {
        return Ok(());
    }
    state
        .notifications
        .permission_generation
        .fetch_add(1, Ordering::AcqRel);
    state.update_status(|status| status.notification_permission_pending = true);
    let shown = state.clone();
    state.spawn_session_task(&tokio::runtime::Handle::current(), async move {
        let _guard = PermissionGuard(&shown.notifications.requesting_permission);
        let result = shown.notifications.backend.request_permission().await;
        shown.update_status(|status| {
            status.notification_permission_pending = false;
            if let Ok(permission) = &result {
                status.notification_permission = *permission;
            }
        });
        match result {
            Ok(Permission::Denied | Permission::Unsupported) => shown
                .publish_last_error("Notifications are unavailable or disabled in system settings"),
            Err(error) => shown.publish_last_error(error.to_string()),
            _ => {}
        }
    });
    Ok(())
}
pub(crate) fn refresh_permission(state: &crate::modes::app::AppState) -> AppResult<()> {
    if state
        .notifications
        .requesting_permission
        .load(Ordering::Acquire)
    {
        return Ok(());
    }
    let generation = state
        .notifications
        .permission_generation
        .load(Ordering::Acquire);
    if state
        .notifications
        .refreshing_permission
        .swap(true, Ordering::AcqRel)
    {
        return Ok(());
    }
    let shown = state.clone();
    state.spawn_session_task(&tokio::runtime::Handle::current(), async move {
        let _guard = PermissionGuard(&shown.notifications.refreshing_permission);
        let permission = tokio::time::timeout(
            Duration::from_secs(5),
            shown.notifications.backend.permission_status(),
        )
        .await
        .ok()
        .and_then(Result::ok)
        .unwrap_or(Permission::Unsupported);
        // A slow background status result must not overwrite a live prompt.
        if !shown
            .notifications
            .requesting_permission
            .load(Ordering::Acquire)
            && shown
                .notifications
                .permission_generation
                .load(Ordering::Acquire)
                == generation
        {
            shown.update_status(|status| status.notification_permission = permission);
        }
    });
    Ok(())
}

#[cfg(test)]
mod tests {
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
            NotificationPreferences {
                now_playing: true,
                download_errors: true,
            },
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
            track.position_ms += 500;
            service.player(Some(&track));
        }
        track.state = PlaybackState::Paused;
        service.player(Some(&track));
        track.state = PlaybackState::Playing;
        service.player(Some(&track));
        tokio::task::yield_now().await;
        assert!(rx.try_recv().is_err());
        service.player(Some(&player(2)));
        let next = tokio::time::timeout(Duration::from_secs(1), rx.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(first.id, next.id);
        assert_eq!(next.title, "Track 2");
        task.abort();
    }
    #[tokio::test]
    async fn pending_notifications_coalesce_and_disabled_categories_are_silent() {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let service = Arc::new(AppNotifications::new(
            Arc::new(Recorder(tx)),
            NotificationPreferences::default(),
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
        assert_eq!(notification.title, "99 files could not be downloaded");
        service.set_preferences(NotificationPreferences {
            download_errors: false,
            now_playing: false,
        });
        service.download_error("Failed".into(), 1);
        service.player(Some(&player(2)));
        tokio::task::yield_now().await;
        assert!(rx.try_recv().is_err());
        task.abort();
    }
    #[test]
    fn download_alerts_ignore_history_rate_limit_a_batch_and_summarize_at_completion() {
        use tape_transfer::{DownloadState, FailedFile};
        let failure = |n: u8| FailedFile {
            blob: tape_core::ops::BlobId([n; 32]),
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
}
