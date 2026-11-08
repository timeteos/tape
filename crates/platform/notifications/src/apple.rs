use super::*;
pub(super) struct Apple;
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
            if self.permission_status().await? != Permission::Granted {
                return Err(Error::PermissionDenied);
            }
            let mut native = mac_usernotifications::Notification::new()
                .id(&notification.id)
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
            Ok(())
        })
    }
    fn dismiss(&self, id: String) -> NotificationFuture<'_, ()> {
        Box::pin(async move {
            mac_usernotifications::check_bundle().map_err(error)?;
            mac_usernotifications::cancel_pending(&id).await;
            mac_usernotifications::close_delivered(&id).await;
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
