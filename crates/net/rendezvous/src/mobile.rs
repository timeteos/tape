//! The phone's [`NativeLinks`], which Kotlin or Swift installs before the app
//! opens.
use std::sync::{Arc, OnceLock};

use crate::NativeLinks;

static LINKS: OnceLock<Arc<dyn NativeLinks>> = OnceLock::new();

#[uniffi::export]
pub fn install_native_links(links: Arc<dyn NativeLinks>) {
    let _ = LINKS.set(links);
}

pub fn native_links() -> Option<Arc<dyn NativeLinks>> {
    LINKS.get().cloned()
}

/// Keep Android's diagnostic code in the app log without recording credentials.
#[uniffi::export]
pub fn log_wifi_failure(host: bool, fast: bool, reason: i32) {
    let action = if host { "createGroup" } else { "connect" };
    let band = if fast { "5 GHz" } else { "auto" };
    log::warn!("Wi-Fi Direct {action} ({band}) failed: {reason}");
}
