use super::*;
use std::{
    collections::HashMap,
    sync::{
        Mutex, OnceLock, RwLock,
        atomic::{AtomicU64, Ordering},
    },
};
use tokio::sync::oneshot;

#[derive(Debug, uniffi::Error)]
pub enum HostError {
    Failure { reason: String },
}
impl std::fmt::Display for HostError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Failure { reason } => f.write_str(reason),
        }
    }
}
impl std::error::Error for HostError {}
impl From<uniffi::UnexpectedUniFFICallbackError> for HostError {
    fn from(error: uniffi::UnexpectedUniFFICallbackError) -> Self {
        Self::Failure {
            reason: error.to_string(),
        }
    }
}

/// Android calls run on a Rust worker, never the UI thread. Permission
/// requests post to Android's main thread and complete asynchronously by ID.
#[uniffi::export(with_foreign)]
pub trait NotificationHost: Send + Sync {
    fn permission_status(&self) -> Result<String, HostError>;
    fn request_permission(&self, request_id: u64) -> Result<(), HostError>;
    fn show_notification(
        &self,
        id: String,
        title: String,
        body: String,
        image: Option<String>,
    ) -> Result<(), HostError>;
    fn dismiss_notification(&self, id: String) -> Result<(), HostError>;
}
fn host_slot() -> &'static RwLock<Option<Arc<dyn NotificationHost>>> {
    static HOST: OnceLock<RwLock<Option<Arc<dyn NotificationHost>>>> = OnceLock::new();
    HOST.get_or_init(|| RwLock::new(None))
}
fn host() -> Result<Arc<dyn NotificationHost>, Error> {
    host_slot()
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
        .ok_or(Error::Unsupported)
}
#[uniffi::export]
pub fn install_notification_host(host: Arc<dyn NotificationHost>) {
    *host_slot().write().unwrap_or_else(|e| e.into_inner()) = Some(host);
}
fn pending() -> &'static Mutex<HashMap<u64, oneshot::Sender<Permission>>> {
    static PENDING: OnceLock<Mutex<HashMap<u64, oneshot::Sender<Permission>>>> = OnceLock::new();
    PENDING.get_or_init(Mutex::default)
}
fn parse_permission(status: &str) -> Permission {
    match status {
        "granted" => Permission::Granted,
        "not_required" => Permission::NotRequired,
        "not_determined" => Permission::NotDetermined,
        "denied" => Permission::Denied,
        _ => Permission::Unsupported,
    }
}
#[uniffi::export]
pub fn complete_notification_permission(request_id: u64, status: String) {
    if let Some(sender) = pending()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&request_id)
    {
        let _ = sender.send(parse_permission(&status));
    }
}
struct PendingRequest(u64);
impl Drop for PendingRequest {
    fn drop(&mut self) {
        pending()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&self.0);
    }
}
pub struct MobileNotifications;
fn background<T: Send + 'static>(
    job: impl FnOnce() -> Result<T, HostError> + Send + 'static,
) -> NotificationFuture<'static, T> {
    Box::pin(async move {
        tokio::task::spawn_blocking(job)
            .await
            .map_err(|e| Error::Platform(e.to_string()))?
            .map_err(|e| Error::Platform(e.to_string()))
    })
}
impl Notifications for MobileNotifications {
    fn permission_status(&self) -> NotificationFuture<'_, Permission> {
        Box::pin(async {
            let host = host()?;
            Ok(parse_permission(
                &background(move || host.permission_status()).await?,
            ))
        })
    }
    fn request_permission(&self) -> NotificationFuture<'_, Permission> {
        Box::pin(async {
            static NEXT: AtomicU64 = AtomicU64::new(1);
            let host = host()?;
            let id = NEXT.fetch_add(1, Ordering::Relaxed);
            let (sender, receiver) = oneshot::channel();
            pending()
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(id, sender);
            let _guard = PendingRequest(id);
            background(move || host.request_permission(id)).await?;
            receiver.await.map_err(|e| Error::Platform(e.to_string()))
        })
    }
    fn show(&self, notification: Notification) -> NotificationFuture<'_, ()> {
        Box::pin(async move {
            validate(&notification)?;
            if !matches!(
                self.permission_status().await?,
                Permission::Granted | Permission::NotRequired
            ) {
                return Err(Error::PermissionDenied);
            }
            let host = host()?;
            background(move || {
                host.show_notification(
                    notification.id,
                    notification.title,
                    notification.body,
                    notification.image.map(|p| p.to_string_lossy().into_owned()),
                )
            })
            .await
        })
    }
    fn dismiss(&self, id: String) -> NotificationFuture<'_, ()> {
        Box::pin(async move {
            let host = host()?;
            background(move || host.dismiss_notification(id)).await
        })
    }
}

#[cfg(test)]
mod tests;
