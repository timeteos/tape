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
            let mut hints = HashMap::from([("desktop-entry", Value::from(self.app_id.as_str()))]);
            if let Some(image) = &notification.image {
                hints.insert("image-path", Value::from(image.to_string_lossy()));
            }
            let body = escape(&notification.body);
            let notify = |replaces_id, hints| {
                proxy.notify(
                    "Tape",
                    replaces_id,
                    &self.app_id,
                    &notification.title,
                    &body,
                    &[],
                    hints,
                    -1,
                )
            };
            let previous = ids.get(&notification.id).copied().unwrap_or_default();
            let result = notify(previous, hints.clone()).await;
            // Some servers reject replacement IDs after dismissal or restart.
            let id = match result {
                Err(zbus::Error::MethodError(..)) if previous != 0 => {
                    ids.remove(&notification.id);
                    notify(0, hints).await
                }
                result => result,
            }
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

fn platform_error(error: zbus::Error) -> Error {
    Error::Platform(error.to_string())
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}
