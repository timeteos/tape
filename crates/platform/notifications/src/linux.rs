use super::*;
use std::collections::HashMap;
use tokio::sync::{Mutex, OnceCell};
use zbus::{Connection, zvariant::Value};

#[zbus::proxy(
    interface = "org.freedesktop.Notifications",
    default_service = "org.freedesktop.Notifications",
    default_path = "/org/freedesktop/Notifications"
)]
trait DesktopNotifications {
    #[allow(clippy::too_many_arguments)]
    fn notify(
        &self,
        app_name: &str,
        replaces_id: u32,
        app_icon: &str,
        summary: &str,
        body: &str,
        actions: &[&str],
        hints: HashMap<&str, Value<'_>>,
        expire_timeout: i32,
    ) -> zbus::Result<u32>;

    fn close_notification(&self, id: u32) -> zbus::Result<()>;
}

pub(super) struct Linux {
    app_id: String,
    // GNOME ties notifications to the sender's D-Bus name. Keep that name
    // alive across categories, replacements and dismissals.
    connection: OnceCell<Connection>,
    ids: Mutex<HashMap<String, u32>>,
}

impl Linux {
    pub(super) fn new(app_id: &str) -> Self {
        Self {
            app_id: app_id.into(),
            connection: OnceCell::new(),
            ids: Mutex::default(),
        }
    }

    async fn proxy(&self) -> Result<DesktopNotificationsProxy<'_>, Error> {
        let connection = self
            .connection
            .get_or_try_init(Connection::session)
            .await
            .map_err(platform_error)?;
        DesktopNotificationsProxy::new(connection)
            .await
            .map_err(platform_error)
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
        Box::pin(async move {
            validate(&notification)?;
            let mut ids = self.ids.lock().await;
            let proxy = self.proxy().await?;
            // Close the previous notification and post a new one (`replaces_id = 0`)
            // rather than replacing in place. GNOME Shell's MessageTray crashes
            // when a `replaces_id` update arrives while the previous banner is
            // hiding, leaving `_updatingState` stuck true and blocking all
            // banners for the rest of the session.
            if let Some(previous) = ids.remove(&notification.id) {
                let _ = proxy.close_notification(previous).await;
            }
            let hints = build_hints(&self.app_id, &notification);
            let body = escape(&notification.body);
            let id = proxy
                .notify(
                    "Tape",
                    0,
                    &self.app_id,
                    &notification.title,
                    &body,
                    &[],
                    hints,
                    -1,
                )
                .await
                .map_err(platform_error)?;
            ids.insert(notification.id, id);
            Ok(())
        })
    }

    fn dismiss(&self, id: String) -> NotificationFuture<'_, ()> {
        Box::pin(async move {
            let mut ids = self.ids.lock().await;
            if let Some(native_id) = ids.remove(&id) {
                self.proxy()
                    .await?
                    .close_notification(native_id)
                    .await
                    .map_err(platform_error)?;
            }
            Ok(())
        })
    }
}

fn build_hints<'a>(app_id: &'a str, notification: &'a Notification) -> HashMap<&'a str, Value<'a>> {
    let mut hints = HashMap::from([("desktop-entry", Value::from(app_id))]);
    if notification.transient {
        hints.insert("transient", Value::from(true));
    }
    if let Some(image) = &notification.image {
        hints.insert("image-path", Value::from(image.to_string_lossy()));
    }
    hints
}

fn platform_error(error: zbus::Error) -> Error {
    Error::Platform(error.to_string())
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hints_include_desktop_entry_transient_and_image_path() {
        let ephemeral = Notification {
            id: "tape.now-playing".into(),
            title: "Song".into(),
            body: "Artist".into(),
            image: Some(PathBuf::from("/tmp/cover.jpg")),
            transient: true,
        };
        let hints = build_hints("com.timo_obrecht.tape", &ephemeral);
        assert_eq!(
            hints.get("desktop-entry"),
            Some(&Value::from("com.timo_obrecht.tape"))
        );
        assert_eq!(hints.get("transient"), Some(&Value::from(true)));
        assert_eq!(
            hints.get("image-path"),
            Some(&Value::from("/tmp/cover.jpg"))
        );

        let persistent = Notification {
            id: "tape.download-errors".into(),
            title: "Download failed".into(),
            body: "Offline".into(),
            image: None,
            transient: false,
        };
        let hints = build_hints("com.timo_obrecht.tape", &persistent);
        assert!(!hints.contains_key("transient"));
        assert!(!hints.contains_key("image-path"));
    }
}
