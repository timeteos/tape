use windows_sys::Win32::System::SystemInformation::{
    ComputerNamePhysicalDnsHostname, GetComputerNameExW,
};

pub(super) fn read() -> Option<String> {
    let mut length = 0;
    // First call obtains the required buffer size, including the terminator.
    unsafe {
        GetComputerNameExW(
            ComputerNamePhysicalDnsHostname,
            std::ptr::null_mut(),
            &mut length,
        )
    };
    if length == 0 {
        return None;
    }
    let mut buffer = vec![0u16; length as usize];
    if unsafe {
        GetComputerNameExW(
            ComputerNamePhysicalDnsHostname,
            buffer.as_mut_ptr(),
            &mut length,
        )
    } == 0
    {
        return None;
    }
    String::from_utf16(&buffer[..length as usize]).ok()
}
