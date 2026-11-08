use super::*;
use std::{collections::HashMap, sync::Mutex};
pub(super) struct Linux {
    app_id: String,
    handles: Arc<Mutex<HashMap<String, notify_rust::NotificationHandle>>>,
}
impl Linux {
    pub(super) fn new(app_id: &str) -> Self {
        Self {
            app_id: app_id.into(),
            handles: Arc::default(),
        }
    }
}
impl Notifications for Linux {
    fn permission_status(&self) -> NotificationFuture<'_, Permission> {
        Box::pin(async { Ok(Permission::NotRequired) })
    }
    fn request_permission(&self) -> NotificationFuture<'_, Permission> {
        self.permission_status()
    }
    fn show(&self, notification: Notification) -> NotificationFuture<'_, ()> {
        let handles = self.handles.clone();
        let app_id = self.app_id.clone();
        Box::pin(async move {
            validate(&notification)?;
            tokio::task::spawn_blocking(move || {
                let mut handles = handles.lock().unwrap_or_else(|e| e.into_inner());
                let mut native = notify_rust::Notification::new();
                native
                    .appname("Tape")
                    .summary(&notification.title)
                    .body(&escape(&notification.body))
                    .hint(notify_rust::Hint::DesktopEntry(app_id));
                let previous = handles.get(&notification.id).map(|handle| handle.id());
                if let Some(previous) = previous {
                    native.id(previous);
                }
                if let Some(image) = notification.image {
                    native.image_path(&image.to_string_lossy());
                }
                // A notification dismissed or expired has no id any more, and
                // GNOME refuses to replace it: show a new one instead.
                let handle = native
                    .show()
                    .or_else(|error| match previous {
                        Some(_) => native.id(0).show(),
                        None => Err(error),
                    })
                    .map_err(|e| Error::Platform(e.to_string()))?;
                handles.insert(notification.id, handle);
                Ok(())
            })
            .await
            .map_err(|e| Error::Platform(e.to_string()))?
        })
    }
    fn dismiss(&self, id: String) -> NotificationFuture<'_, ()> {
        let handles = self.handles.clone();
        Box::pin(async move {
            tokio::task::spawn_blocking(move || {
                if let Some(handle) = handles
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .remove(&id)
                {
                    handle.close();
                }
            })
            .await
            .map_err(|e| Error::Platform(e.to_string()))
        })
    }
}
fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}
