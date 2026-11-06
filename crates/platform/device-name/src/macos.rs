use core_foundation::base::TCFType;
use core_foundation::string::{CFString, CFStringRef};

#[link(name = "SystemConfiguration", kind = "framework")]
unsafe extern "C" {
    fn SCDynamicStoreCopyComputerName(
        store: *const std::ffi::c_void,
        encoding: *mut u32,
    ) -> CFStringRef;
}

pub(super) fn read() -> Option<String> {
    // A null store requests a temporary session. Copy transfers ownership;
    // CFString releases the result when it leaves this scope.
    let name = unsafe { SCDynamicStoreCopyComputerName(std::ptr::null(), std::ptr::null_mut()) };
    if name.is_null() {
        return None;
    }
    Some(unsafe { CFString::wrap_under_create_rule(name) }.to_string())
}
