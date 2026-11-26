//! UserNotifications. On macOS, replacing a delivered notification in place
//! holds its banner back about a second, so each `show` posts under a new
//! system ID (`<id>#<nanos>`) and then removes the ones it replaces.
use super::*;

/// Shows and dismissals run one at a time: overlapping ones for an ID could
/// each remove the notification the other just posted.
#[derive(Default)]
pub(super) struct Apple {
    operations: tokio::sync::Mutex<()>,
}

/// Whether `system_id` is one of `id`'s notifications (`id` may contain `#`).
fn is_shown_as(id: &str, system_id: &str) -> bool {
    system_id
        .rsplit_once('#')
        .is_some_and(|(shown, _)| shown == id)
}

/// Removes `id`'s delivered notifications other than `keep`.
async fn remove_delivered(id: &str, keep: Option<&str>) {
    for system_id in mac_usernotifications::get_delivered_notification_ids().await {
        if is_shown_as(id, &system_id) && keep != Some(system_id.as_str()) {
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
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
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
            remove_delivered(&notification.id, Some(&system_id)).await;
            Ok(())
        })
    }
    fn dismiss(&self, id: String) -> NotificationFuture<'_, ()> {
        Box::pin(async move {
            mac_usernotifications::check_bundle().map_err(error)?;
            let _operation = self.operations.lock().await;
            for system_id in mac_usernotifications::get_pending_notification_ids().await {
                if is_shown_as(&id, &system_id) {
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
    fn a_notification_is_shown_under_its_id_and_a_suffix() {
        assert!(is_shown_as("tape.now-playing", "tape.now-playing#17"));
        assert!(!is_shown_as("tape.now-playing", "tape.now-playing"));
        assert!(!is_shown_as(
            "tape.now-playing",
            "tape.now-playing-other#17"
        ));
        assert!(!is_shown_as("tape.now", "tape.now-playing#17"));
        assert!(is_shown_as("mix#live", "mix#live#17"));
        assert!(!is_shown_as("mix", "mix#live#17"));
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
