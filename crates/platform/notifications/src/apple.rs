//! UserNotifications. On macOS, Notification Center animates a replaced
//! banner away before showing the new one (about a second), and removing a
//! notification whose banner is on screen takes the next banner down with it.
//! So each `show` posts under a new system ID (`<id>#<nanos posted>`), and the
//! ones it replaces are removed once their banners have expired.
use super::*;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// A banner is cleared five seconds after it shows, and it may wait a moment
/// behind another one first.
const BANNER_EXPIRED: Duration = Duration::from_secs(7);

/// Shows and dismissals run one at a time: overlapping ones for an ID could
/// each remove the notification the other just posted.
#[derive(Default)]
pub(super) struct Apple {
    operations: Arc<tokio::sync::Mutex<()>>,
}

/// When one of `id`'s notifications was posted, from its system ID (`id` may
/// contain `#`); `None` for another notification's.
fn posted(id: &str, system_id: &str) -> Option<u128> {
    let (shown, nanos) = system_id.rsplit_once('#')?;
    (shown == id).then(|| nanos.parse().ok())?
}

/// Removes `id`'s delivered notifications posted before `before`, or all of
/// them without it.
async fn remove_delivered(id: &str, before: Option<u128>) {
    for system_id in mac_usernotifications::get_delivered_notification_ids().await {
        if posted(id, &system_id).is_some_and(|at| before.is_none_or(|before| at < before)) {
            mac_usernotifications::close_delivered(&system_id).await;
        }
    }
}
fn error(error: mac_usernotifications::Error) -> Error {
    Error::Platform(error.to_string())
}
impl Notifications for Apple {
    fn permission_status(&self) -> NotificationFuture<'_, Permission> {
        Box::pin(async {
            use mac_usernotifications::AuthorizationStatus as Status;
            let status = mac_usernotifications::get_notification_settings()
                .await
                .map_err(error)?;
            Ok(match status.authorization_status {
                Status::Authorized | Status::Provisional | Status::Ephemeral => Permission::Granted,
                Status::NotDetermined => Permission::NotDetermined,
                _ => Permission::Denied,
            })
        })
    }
    fn request_permission(&self) -> NotificationFuture<'_, Permission> {
        Box::pin(async {
            Ok(
                if mac_usernotifications::request_auth().await.map_err(error)? {
                    Permission::Granted
                } else {
                    Permission::Denied
                },
            )
        })
    }
    fn show(&self, notification: Notification) -> NotificationFuture<'_, ()> {
        Box::pin(async move {
            validate(&notification)?;
            let _operation = self.operations.lock().await;
            if self.permission_status().await? != Permission::Granted {
                return Err(Error::PermissionDenied);
            }
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |elapsed| elapsed.as_nanos());
            let system_id = format!("{}#{nanos}", notification.id);
            let mut native = mac_usernotifications::Notification::new()
                .id(&system_id)
                .title(notification.title)
                .message(notification.body);
            // UNNotificationAttachment may MOVE the file into the OS store.
            // Pass only a disposable copy, never a library thumbnail/original.
            let attachment = if let Some(image) = notification.image {
                tokio::task::spawn_blocking(move || copy_artwork(&image))
                    .await
                    .ok()
                    .and_then(Result::ok)
            } else {
                None
            };
            if let Some(ref attachment) = attachment {
                native = native.image_path(attachment.path().to_string_lossy());
            }
            let result = native.send().await.map_err(error);
            // The guard also cleans up on errors/cancellation. If Apple moved
            // the copy, dropping it only attempts to unlink its old temp path.
            drop(attachment);
            result?;
            let operations = self.operations.clone();
            tokio::spawn(async move {
                tokio::time::sleep(BANNER_EXPIRED).await;
                let _operation = operations.lock().await;
                remove_delivered(&notification.id, Some(nanos)).await;
            });
            Ok(())
        })
    }
    fn dismiss(&self, id: String) -> NotificationFuture<'_, ()> {
        Box::pin(async move {
            mac_usernotifications::check_bundle().map_err(error)?;
            let _operation = self.operations.lock().await;
            for system_id in mac_usernotifications::get_pending_notification_ids().await {
                if posted(&id, &system_id).is_some() {
                    mac_usernotifications::cancel_pending(&system_id).await;
                }
            }
            remove_delivered(&id, None).await;
            Ok(())
        })
    }
}

fn copy_artwork(source: &std::path::Path) -> std::io::Result<tempfile::NamedTempFile> {
    let extension = source
        .extension()
        .and_then(|value| value.to_str())
        .filter(|value| value.len() <= 10 && value.chars().all(|ch| ch.is_ascii_alphanumeric()))
        .unwrap_or("png");
    let copy = tempfile::Builder::new()
        .prefix("tape-notification-")
        .suffix(&format!(".{extension}"))
        .tempfile()?;
    std::fs::copy(source, copy.path())?;
    Ok(copy)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_notification_is_shown_under_its_id_and_when_it_was_posted() {
        assert_eq!(posted("tape.now-playing", "tape.now-playing#17"), Some(17));
        assert_eq!(posted("tape.now-playing", "tape.now-playing"), None);
        assert_eq!(
            posted("tape.now-playing", "tape.now-playing-other#17"),
            None
        );
        assert_eq!(posted("tape.now", "tape.now-playing#17"), None);
        assert_eq!(posted("mix#live", "mix#live#17"), Some(17));
        assert_eq!(posted("mix", "mix#live#17"), None);
        assert_eq!(posted("mix", "mix#live"), None);
    }
    #[test]
    fn apple_moving_attachment_never_consumes_library_artwork() {
        let library = tempfile::tempdir().unwrap();
        let source = library.path().join("cover.jpg");
        std::fs::write(&source, b"original artwork").unwrap();
        let copy = copy_artwork(&source).unwrap();
        assert_eq!(copy.path().extension().unwrap(), "jpg");
        let os_store = tempfile::tempdir().unwrap();
        let moved = os_store.path().join("notification.jpg");
        std::fs::rename(copy.path(), &moved).unwrap();
        drop(copy);
        assert_eq!(std::fs::read(&source).unwrap(), b"original artwork");
        assert_eq!(std::fs::read(&moved).unwrap(), b"original artwork");
    }
    #[test]
    fn discarded_attachment_removes_only_the_disposable_copy() {
        let library = tempfile::tempdir().unwrap();
        let source = library.path().join("cover.png");
        std::fs::write(&source, b"original artwork").unwrap();
        let copy = copy_artwork(&source).unwrap();
        let temporary = copy.path().to_owned();
        drop(copy);
        assert!(!temporary.exists());
        assert_eq!(std::fs::read(&source).unwrap(), b"original artwork");
    }
}
