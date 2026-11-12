use std::sync::{Arc, Mutex};

/// One current name across library sessions. Failed reads retain the last
/// successful name, rather than announcing a generated replacement.
pub(crate) struct DeviceName {
    provider: Arc<dyn crate::DeviceNameProvider>,
    last: Mutex<String>,
}

impl DeviceName {
    pub(crate) fn new(initial: String, provider: Arc<dyn crate::DeviceNameProvider>) -> Self {
        Self {
            provider,
            last: Mutex::new(initial),
        }
    }

    pub(crate) fn current(&self) -> String {
        let current = self
            .provider
            .device_name()
            .and_then(tape_device_name::nonempty);
        let mut last = self.last.lock().unwrap_or_else(|error| error.into_inner());
        if let Some(current) = current {
            *last = current;
        }
        last.clone()
    }
}
