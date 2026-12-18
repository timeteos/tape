use super::*;
use ::windows::{
    Data::Xml::Dom::XmlDocument,
    UI::Notifications::{
        NotificationSetting, ToastNotification, ToastNotificationManager, ToastNotifier,
    },
    Win32::{
        Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_NOT_FOUND},
        Storage::Packaging::Appx::GetCurrentPackageFullName,
    },
    core::HSTRING,
};
pub(super) struct Windows {
    /// The sender an unpackaged app registers; `None` in a package, whose own
    /// identity sends its notifications.
    app_id: Option<String>,
}
impl Windows {
    pub(super) fn new(app_id: &str) -> Self {
        let mut length = 0;
        // SAFETY: a zero length with no buffer only asks for the name's size.
        let packaged =
            unsafe { GetCurrentPackageFullName(&mut length, None) } == ERROR_INSUFFICIENT_BUFFER;
        Self {
            app_id: (!packaged).then(|| app_id.into()),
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
fn notifier(app_id: Option<&str>) -> Result<ToastNotifier, Error> {
    let Some(app_id) = app_id else {
        return ToastNotificationManager::CreateToastNotifier().map_err(error);
    };
    // An unpackaged app needs a registered identity even when launched directly.
    let key = windows_registry::CURRENT_USER
        .create(format!(r"Software\Classes\AppUserModelId\{app_id}"))
        .map_err(|error| {
            Error::Platform(format!("registering Windows notification sender: {error}"))
        })?;
    if key.get_string("DisplayName").is_err() {
        key.set_string("DisplayName", "Tape").map_err(|error| {
            Error::Platform(format!("naming Windows notification sender: {error}"))
        })?;
    }
    ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(app_id)).map_err(error)
}

fn enabled(notifier: &ToastNotifier) -> Result<bool, Error> {
    match notifier.Setting() {
        Ok(setting) => Ok(setting == NotificationSetting::Enabled),
        // Windows 10 can create the sender's settings only after its first toast.
        Err(error) if error.code() == ERROR_NOT_FOUND.to_hresult() => Ok(true),
        Err(cause) => Err(error(cause)),
    }
}
impl Notifications for Windows {
    fn permission_status(&self) -> NotificationFuture<'_, Permission> {
        let app_id = self.app_id.clone();
        background(move || {
            let notifier = notifier(app_id.as_deref())?;
            Ok(if enabled(&notifier)? {
                Permission::NotRequired
            } else {
                Permission::Denied
            })
        })
    }
    fn request_permission(&self) -> NotificationFuture<'_, Permission> {
        self.permission_status()
    }
    fn show(&self, notification: Notification) -> NotificationFuture<'_, ()> {
        let app_id = self.app_id.clone();
        background(move || {
            validate(&notification)?;
            let notifier = notifier(app_id.as_deref())?;
            if !enabled(&notifier)? {
                return Err(Error::PermissionDenied);
            }
            let doc = XmlDocument::new().map_err(error)?;
            // Windows tags have a 16-character limit. A stable hash preserves
            // the common string-ID API without truncating IDs into collisions.
            let tag = tag(&notification.id);
            let image = notification
                .image
                .and_then(|path| url::Url::from_file_path(path).ok())
                .map(|uri| {
                    format!(
                        "<image placement=\"appLogoOverride\" src=\"{}\"/>",
                        escape(uri.as_str())
                    )
                })
                .unwrap_or_default();
            doc.LoadXml(&HSTRING::from(format!("<toast><visual><binding template=\"ToastGeneric\"><text>{}</text><text>{}</text>{image}</binding></visual><audio silent=\"true\"/></toast>", escape(&notification.title), escape(&notification.body)))).map_err(error)?;
            let toast = ToastNotification::CreateToastNotification(&doc).map_err(error)?;
            toast.SetTag(&HSTRING::from(tag)).map_err(error)?;
            toast.SetGroup(&HSTRING::from("Tape")).map_err(error)?;
            notifier.Show(&toast).map_err(error)
        })
    }
    fn dismiss(&self, id: String) -> NotificationFuture<'_, ()> {
        let app_id = self.app_id.clone();
        background(move || {
            let history = ToastNotificationManager::History().map_err(error)?;
            let (tag, group) = (HSTRING::from(tag(&id)), HSTRING::from("Tape"));
            match app_id {
                Some(app_id) => {
                    history.RemoveGroupedTagWithId(&tag, &group, &HSTRING::from(app_id))
                }
                None => history.RemoveGroupedTag(&tag, &group),
            }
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
        // Let the Windows bindings initialize COM as needed. Tearing down a
        // per-call apartment can invalidate their cached factories.
        tokio::task::spawn_blocking(job)
            .await
            .map_err(|error| Error::Platform(error.to_string()))?
    })
}
