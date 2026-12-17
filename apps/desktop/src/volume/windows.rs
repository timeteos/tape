//! Windows Core Audio endpoint volume, shared with the system mixer.
use super::{OutputVolume, percent};
use windows::Win32::{
    Media::Audio::{
        Endpoints::IAudioEndpointVolume, IMMDeviceEnumerator, MMDeviceEnumerator, eConsole, eRender,
    },
    System::Com::*,
};
use windows::core::Result;

fn endpoint<T>(f: impl FnOnce(String, IAudioEndpointVolume) -> Result<T>) -> Option<T> {
    struct Apartment;
    impl Drop for Apartment {
        fn drop(&mut self) {
            // SAFETY: balances the successful call on this thread.
            unsafe { CoUninitialize() }
        }
    }
    // SAFETY: all COM interfaces are used and dropped on this thread before
    // uninitialization. GetId returns a CoTaskMemAlloc string owned by us.
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok().ok()?;
        let _apartment = Apartment;
        let devices: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        let device = devices.GetDefaultAudioEndpoint(eRender, eConsole).ok()?;
        let raw = device.GetId().ok()?;
        let id = raw.to_string();
        CoTaskMemFree(Some(raw.0.cast()));
        let volume = device.Activate(CLSCTX_ALL, None).ok()?;
        f(id.ok()?, volume).ok()
    }
}

pub(super) fn read() -> Option<OutputVolume> {
    // SAFETY: endpoint keeps the COM apartment alive for these calls.
    endpoint(|id, volume| unsafe {
        Ok(OutputVolume {
            id,
            name: "System output".into(),
            percent: percent(volume.GetMasterVolumeLevelScalar()?),
            muted: volume.GetMute()?.as_bool(),
        })
    })
}

pub(super) fn set(id: &str, level: u8) -> bool {
    endpoint(|current, volume| {
        if current != id {
            return Ok(false);
        }
        // SAFETY: the percentage was validated, and GUID context is optional.
        unsafe {
            volume.SetMasterVolumeLevelScalar(f32::from(level) / 100., std::ptr::null())?;
            if level > 0 && volume.GetMute()?.as_bool() {
                volume.SetMute(false, std::ptr::null())?;
            }
        }
        Ok(true)
    })
    .unwrap_or(false)
}
