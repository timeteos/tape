use super::*;
use ::windows::{
    Data::Xml::Dom::XmlDocument,
    UI::Notifications::{NotificationSetting, ToastNotification, ToastNotificationManager},
    core::HSTRING,
};
pub(super) struct Windows {
    app_id: String,
}
impl Windows {
    pub(super) fn new(app_id: &str) -> Self {
        Self {
            app_id: app_id.into(),
        }
    }
}
fn error(error: ::windows::core::Error) -> Error {
    Error::Platform(error.to_string())
}
fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}
impl Notifications for Windows {
    fn permission_status(&self) -> NotificationFuture<'_, Permission> {
        let app_id = self.app_id.clone();
        background(move || {
            let notifier =
                ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(&app_id))
                    .map_err(error)?;
            Ok(
                if notifier.Setting().map_err(error)? == NotificationSetting::Enabled {
                    Permission::NotRequired
                } else {
                    Permission::Denied
                },
            )
        })
    }
    fn request_permission(&self) -> NotificationFuture<'_, Permission> {
        self.permission_status()
    }
    fn show(&self, notification: Notification) -> NotificationFuture<'_, ()> {
        let app_id = self.app_id.clone();
        background(move || {
            validate(&notification)?;
            let notifier =
                ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(&app_id))
                    .map_err(error)?;
            if notifier.Setting().map_err(error)? != NotificationSetting::Enabled {
                return Err(Error::PermissionDenied);
            }
            let doc = XmlDocument::new().map_err(error)?;
            // Windows tags have a 16-character limit. A stable hash preserves
            // the common string-ID API without truncating IDs into collisions.
            let tag = tag(&notification.id);
            let image = notification
                .image
                .filter(|p| p.is_absolute())
                .map(|p| {
                    format!(
                        "<image placement=\"appLogoOverride\" src=\"{}\"/>",
                        escape(&p.to_string_lossy())
                    )
                })
                .unwrap_or_default();
            doc.LoadXml(&HSTRING::from(format!("<toast><visual><binding template=\"ToastGeneric\"><text>{}</text><text>{}</text>{image}</binding></visual><audio silent=\"true\"/></toast>", escape(&notification.title), escape(&notification.body)))).map_err(error)?;
            let toast = ToastNotification::CreateToastNotification(&doc).map_err(error)?;
            toast.SetTag(&HSTRING::from(tag)).map_err(error)?;
            toast.SetGroup(&HSTRING::from("Tape")).map_err(error)?;
            ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(&app_id))
                .map_err(error)?
                .Show(&toast)
                .map_err(error)
        })
    }
    fn dismiss(&self, id: String) -> NotificationFuture<'_, ()> {
        let app_id = self.app_id.clone();
        background(move || {
            ToastNotificationManager::History()
                .map_err(error)?
                .RemoveGroupedTagWithId(
                    &HSTRING::from(tag(&id)),
                    &HSTRING::from("Tape"),
                    &HSTRING::from(&app_id),
                )
                .map_err(error)
        })
    }
}
fn tag(id: &str) -> String {
    let hash = id.bytes().fold(0xcbf29ce484222325u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3)
    });
    format!("{hash:016x}")
}

fn background<T: Send + 'static>(
    job: impl FnOnce() -> Result<T, Error> + Send + 'static,
) -> NotificationFuture<'static, T> {
    Box::pin(async move {
        tokio::task::spawn_blocking(job)
            .await
            .map_err(|error| Error::Platform(error.to_string()))?
    })
}
