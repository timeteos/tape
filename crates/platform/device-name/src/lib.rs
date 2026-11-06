//! Read the user-facing system name afresh, independently of device identity.
//!
//! Mobile hosts supply their native name to TapeAppConfig: UIKit on iOS,
//! Settings.Global on Android. This crate deliberately does not substitute
//! their Unix hostname for that user-facing name.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "windows")]
mod windows;

/// Injectable so the application can also accept a native mobile reader.
pub trait DeviceNameProvider: Send + Sync {
    /// `None` means unavailable: retain the last known name.
    fn device_name(&self) -> Option<String>;
}

#[derive(Default)]
pub struct SystemDeviceName;

impl DeviceNameProvider for SystemDeviceName {
    fn device_name(&self) -> Option<String> {
        system_device_name()
    }
}

pub fn system_device_name() -> Option<String> {
    #[cfg(target_os = "linux")]
    let name = linux::read();
    #[cfg(target_os = "macos")]
    let name = macos::read();
    #[cfg(target_os = "windows")]
    let name = windows::read();
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    let name: Option<String> = None;
    name.and_then(nonempty)
}

/// Shared validation for system names and values supplied by native hosts.
pub fn nonempty(name: String) -> Option<String> {
    let name = name.trim();
    (!name.is_empty() && !name.chars().any(char::is_control)).then(|| name.to_owned())
}

#[cfg(test)]
mod tests {
    #[test]
    fn validates_native_names_without_losing_unicode() {
        assert_eq!(
            super::nonempty("  Portable de Zoé  ".into()),
            Some("Portable de Zoé".into())
        );
        for name in ["", "   ", "bad\0name", "bad\nname"] {
            assert_eq!(super::nonempty(name.into()), None);
        }
    }
}
