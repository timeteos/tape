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
