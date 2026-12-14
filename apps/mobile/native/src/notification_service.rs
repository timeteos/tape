use std::sync::Arc;
pub(crate) fn platform() -> Arc<dyn tape_app::Notifications> {
    #[cfg(any(target_os = "ios", target_os = "android"))]
    {
        tape_notifications::platform("com.tape.mobile")
    }
    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    {
        Arc::new(tape_notifications::Unavailable)
    }
}
