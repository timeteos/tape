//! App policy for local OS notifications. No network messages or catalog ops.
use crate::runtime::RuntimeNode;
use crate::{
    AppResult, DeviceSettings, NotificationPreferences, PlaybackState, PlayerViewModel,
    SYSTEM_ARTWORK_EDGE,
};
use std::path::Path;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicU64, Ordering},
};
use std::time::{Duration, Instant};
use tape_notifications::{Notification, Notifications, Permission};
use tokio::sync::watch;

const NOW_PLAYING: &str = "tape.now-playing";
const DOWNLOAD_ERRORS: &str = "tape.download-errors";
/// macOS shows a banner for at least a second and queues the ones that come
/// sooner, which then show late: track changes are announced a little less
/// than once a second, the newest one when several come in between.
const TRACK_INTERVAL: Duration = Duration::from_millis(1250);

#[derive(Clone, Debug)]
struct Pending {
    revision: u64,
    notification: Option<Notification>,
}

pub(crate) struct AppNotifications {
    pub(crate) backend: Arc<dyn Notifications>,
    settings: RuntimeNode<DeviceSettings>,
    window_active: Arc<AtomicBool>,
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
        settings: RuntimeNode<DeviceSettings>,
        window_active: Arc<AtomicBool>,
    ) -> Self {
        Self {
            backend,
            settings,
            window_active,
            track: Mutex::new(None),
            requesting_permission: AtomicBool::new(false),
            refreshing_permission: AtomicBool::new(false),
            permission_generation: AtomicU64::new(0),
            pending: watch::channel([None, None]).0,
        }
    }
    pub(crate) fn clear_disabled(
        &self,
        previous: NotificationPreferences,
        next: NotificationPreferences,
    ) {
        if previous.now_playing && !next.now_playing {
            self.set_slot(0, None);
        }
        if previous.download_errors && !next.download_errors {
            self.set_slot(1, None);
        }
    }
    fn set_slot(&self, index: usize, notification: Option<Notification>) {
        self.pending.send_modify(|pending| {
            let revision = pending[index]
                .as_ref()
                .map_or(1, |previous| previous.revision.wrapping_add(1));
            pending[index] = Some(Pending {
                revision,
                notification,
            });
        });
    }
    pub(crate) fn player(&self, player: Option<&PlayerViewModel>) {
        let mut previous = self.track.lock().unwrap_or_else(|e| e.into_inner());
        let Some(player) = player.filter(|p| p.state != PlaybackState::Stopped) else {
            *previous = None;
            return;
        };
        // Pausing, resuming or a move of the position are not track changes.
        if player.state != PlaybackState::Playing
            || player.track_id.is_none()
            || *previous == player.track_id
        {
            return;
        }
        *previous = player.track_id.clone();
        if self.window_active.load(Ordering::Relaxed) {
            return;
        }
        self.settings.read(|settings| {
            if settings.notifications.now_playing
                && !cfg!(any(target_os = "ios", target_os = "android"))
            {
                self.set_slot(
                    0,
                    Some(Notification {
                        id: NOW_PLAYING.into(),
                        title: player.title.clone(),
                        body: player.artist.clone(),
                        image: player
                            .artwork
                            .as_ref()
                            .and_then(|artwork| artwork.path(SYSTEM_ARTWORK_EDGE))
                            .map(Path::to_path_buf),
                        transient: true,
                    }),
                );
            }
        });
    }
    pub(crate) fn download_error(&self, reason: String, count: usize) {
        self.settings.read(|settings| {
            if settings.notifications.download_errors {
                self.set_slot(
                    1,
                    Some(Notification {
                        id: DOWNLOAD_ERRORS.into(),
                        // Audio files only: a cover that fails says nothing.
                        title: if count == 1 {
                            "Download failed".into()
                        } else {
                            format!("{count} tracks could not be downloaded")
                        },
                        body: reason,
                        image: None,
                        transient: false,
                    }),
                );
            }
        });
    }
    pub(crate) async fn run(&self) {
        let mut pending = self.pending.subscribe();
        let mut sent = [0, 0];
        let mut track_shown: Option<tokio::time::Instant> = None;
        loop {
            let track_waiting = pending.borrow()[0]
                .as_ref()
                .is_some_and(|item| item.revision != sent[0] && item.notification.is_some());
            if track_waiting && let Some(shown) = track_shown {
                tokio::time::sleep_until(shown + TRACK_INTERVAL).await;
            }
            let current = pending.borrow_and_update().clone();
            for (index, item) in current.into_iter().enumerate() {
                let Some(item) = item.filter(|item| item.revision != sent[index]) else {
                    continue;
                };
                sent[index] = item.revision;
                let preferences = self.settings.read(|settings| settings.notifications);
                let enabled = [
                    preferences.now_playing
                        && !cfg!(any(target_os = "ios", target_os = "android"))
                        && !self.window_active.load(Ordering::Relaxed),
                    preferences.download_errors,
                ][index];
                if item.notification.is_some() && !enabled {
                    continue;
                }
                if index == 0 && item.notification.is_some() {
                    track_shown = Some(tokio::time::Instant::now());
                }
                // Delivery problems are diagnostics, never another user notification.
                let delivery = match item.notification {
                    Some(notification) => self.backend.show(notification),
                    None => self
                        .backend
                        .dismiss([NOW_PLAYING, DOWNLOAD_ERRORS][index].into()),
                };
                match tokio::time::timeout(Duration::from_secs(5), delivery).await {
                    Ok(Ok(())) => {}
                    Ok(Err(error)) => log::warn!("notification unavailable: {error}"),
                    Err(_) => log::warn!("notification delivery timed out"),
                }
            }
            if pending.changed().await.is_err() {
                break;
            }
        }
    }
}

/// New failures of audio files are alerted at most once per five seconds
/// while files remain, and always summarized when none remains. Progress
/// ticks never repeat alerts. Covers download silently and never alert. The
/// count is that of the audio failures listed (capped).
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
        let latest = audio_failures(state).last()?;
        Some((latest.blob, audio_failures(state).count()))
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
        let latest = audio_failures(state).last()?;
        Some((latest.reason.clone(), audio_failures(state).count()))
    }
}

fn audio_failures(
    state: &tape_transfer::DownloadState,
) -> impl DoubleEndedIterator<Item = &tape_transfer::FailedFile> {
    (state.failures.iter()).filter(|failure| failure.kind == tape_transfer::FileKind::Audio)
}

pub(crate) fn handle(
    state: &crate::state::app::AppState,
    command: crate::NotificationCommand,
) -> AppResult<()> {
    use crate::NotificationCommand::*;
    match command {
        RequestNotificationPermission => {
            request_permission(state);
            Ok(())
        }
        RefreshNotificationPermission => {
            refresh_permission(state);
            Ok(())
        }
    }
}

// The OS dialog can stay open indefinitely. Neither the request nor a status
// query belongs on the serial command queue. Guards reset even on task abort.
struct PermissionGuard<'a>(&'a AtomicBool);
impl Drop for PermissionGuard<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}
pub(crate) fn request_permission(state: &crate::state::app::AppState) {
    if state
        .notifications
        .requesting_permission
        .swap(true, Ordering::AcqRel)
    {
        return;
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
            Ok(Permission::Denied | Permission::Unsupported) => {
                shown.publish_last_error(crate::AppError::Unavailable(
                    "Notifications are unavailable or disabled in system settings",
                ))
            }
            Err(error) => shown.publish_last_error(crate::AppError::Failed(error.to_string())),
            _ => {}
        }
    });
}
pub(crate) fn refresh_permission(state: &crate::state::app::AppState) {
    if state
        .notifications
        .requesting_permission
        .load(Ordering::Acquire)
    {
        return;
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
        return;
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
}

#[cfg(test)]
mod tests;
