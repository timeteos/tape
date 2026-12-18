//! Local OS notifications. App policy, download state and playback stay outside.
use std::{future::Future, path::PathBuf, pin::Pin, sync::Arc};

#[cfg(feature = "uniffi")]
uniffi::setup_scaffolding!();
#[cfg(feature = "uniffi")]
mod mobile;
#[cfg(feature = "uniffi")]
pub use mobile::{
    HostError, MobileNotifications, NotificationHost, complete_notification_permission,
    install_notification_host,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notification {
    /// Stable within the app: showing the same ID replaces the previous notice.
    pub id: String,
    pub title: String,
    pub body: String,
    pub image: Option<PathBuf>,
    /// Ephemeral notice: once its banner hides, the OS should not keep it in
    /// the notification panel (when supported).
    pub transient: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Permission {
    Granted,
    NotDetermined,
    Denied,
    /// The OS has no separate runtime prompt; delivery may still be disabled.
    NotRequired,
    #[default]
    Unknown,
    Unsupported,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    Unsupported,
    PermissionDenied,
    InvalidNotification,
    Platform(String),
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unsupported => f.write_str("notifications are unavailable"),
            Self::PermissionDenied => f.write_str("notification permission denied"),
            Self::InvalidNotification => f.write_str("notification ID and title must not be empty"),
            Self::Platform(reason) => f.write_str(reason),
        }
    }
}
impl std::error::Error for Error {}
pub type NotificationFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, Error>> + Send + 'a>>;

/// Native implementations may be injected by a mobile host. Calls must not
/// block a UI thread. `show` never requests permission implicitly.
pub trait Notifications: Send + Sync {
    fn permission_status(&self) -> NotificationFuture<'_, Permission>;
    fn request_permission(&self) -> NotificationFuture<'_, Permission>;
    fn show(&self, notification: Notification) -> NotificationFuture<'_, ()>;
    fn dismiss(&self, id: String) -> NotificationFuture<'_, ()>;
}

#[derive(Default)]
pub struct Unavailable;
impl Notifications for Unavailable {
    fn permission_status(&self) -> NotificationFuture<'_, Permission> {
        Box::pin(async { Ok(Permission::Unsupported) })
    }
    fn request_permission(&self) -> NotificationFuture<'_, Permission> {
        self.permission_status()
    }
    fn show(&self, _: Notification) -> NotificationFuture<'_, ()> {
        Box::pin(async { Err(Error::Unsupported) })
    }
    fn dismiss(&self, _: String) -> NotificationFuture<'_, ()> {
        Box::pin(async { Err(Error::Unsupported) })
    }
}

#[cfg(all(feature = "native", any(target_os = "macos", target_os = "ios")))]
mod apple;
#[cfg(all(feature = "native", target_os = "linux"))]
mod linux;
#[cfg(all(feature = "native", target_os = "windows"))]
mod windows;

/// `app_id` is the stable desktop application identity.
pub fn platform(app_id: &str) -> Arc<dyn Notifications> {
    #[cfg(all(target_os = "android", feature = "uniffi"))]
    {
        let _ = app_id;
        Arc::new(mobile::MobileNotifications)
    }
    #[cfg(all(feature = "native", any(target_os = "macos", target_os = "ios")))]
    {
        let _ = app_id;
        Arc::new(apple::Apple::default())
    }
    #[cfg(all(feature = "native", target_os = "linux"))]
    {
        Arc::new(linux::Linux::new(app_id))
    }
    #[cfg(all(feature = "native", target_os = "windows"))]
    {
        Arc::new(windows::Windows::new(app_id))
    }
    #[cfg(not(any(
        all(target_os = "android", feature = "uniffi"),
        all(
            feature = "native",
            any(
                target_os = "macos",
                target_os = "ios",
                target_os = "linux",
                target_os = "windows"
            )
        )
    )))]
    {
        let _ = app_id;
        Arc::new(Unavailable)
    }
}

#[cfg(any(
    feature = "uniffi",
    all(
        feature = "native",
        any(
            target_os = "macos",
            target_os = "ios",
            target_os = "linux",
            target_os = "windows"
        )
    )
))]
fn validate(notification: &Notification) -> Result<(), Error> {
    if notification.id.trim().is_empty() || notification.title.trim().is_empty() {
        Err(Error::InvalidNotification)
    } else {
        Ok(())
    }
}
