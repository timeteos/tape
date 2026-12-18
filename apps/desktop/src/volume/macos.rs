//! Core Audio's virtual main volume for the current default output device.
use super::{OutputVolume, percent};
use objc2_core_audio::*;
use std::ptr::{NonNull, null};

// kAudioHardwareServiceDeviceProperty_VirtualMainVolume (AudioToolbox).
const VOLUME: u32 = u32::from_be_bytes(*b"vmvc");

fn address(selector: u32) -> AudioObjectPropertyAddress {
    AudioObjectPropertyAddress {
        mSelector: selector,
        mScope: if selector == kAudioHardwarePropertyDefaultOutputDevice {
            kAudioObjectPropertyScopeGlobal
        } else {
            kAudioObjectPropertyScopeOutput
        },
        mElement: kAudioObjectPropertyElementMain,
    }
}

// All three properties used here are four bytes (AudioDeviceID, Float32, UInt32).
fn get(device: u32, selector: u32) -> Option<u32> {
    let mut value = 0u32;
    let mut size = 4;
    // SAFETY: address, size and output remain valid throughout the synchronous call.
    let result = unsafe {
        AudioObjectGetPropertyData(
            device,
            NonNull::from(&mut address(selector)),
            0,
            null(),
            NonNull::from(&mut size),
            NonNull::from(&mut value).cast(),
        )
    };
    (result == 0 && size == 4).then_some(value)
}

fn write(device: u32, selector: u32, mut value: u32) -> bool {
    // SAFETY: both pointers are live and the value is exactly four bytes.
    unsafe {
        AudioObjectSetPropertyData(
            device,
            NonNull::from(&mut address(selector)),
            0,
            null(),
            4,
            NonNull::from(&mut value).cast(),
        ) == 0
    }
}

fn output() -> Option<u32> {
    let device = get(
        kAudioObjectSystemObject as u32,
        kAudioHardwarePropertyDefaultOutputDevice,
    )?;
    let mut writable = 0;
    // SAFETY: both pointers reference live stack variables of the requested type.
    let result = unsafe {
        AudioObjectIsPropertySettable(
            device,
            NonNull::from(&mut address(VOLUME)),
            NonNull::from(&mut writable),
        )
    };
    (result == 0 && writable != 0).then_some(device)
}

pub(super) fn read() -> Option<OutputVolume> {
    let device = output()?;
    Some(OutputVolume {
        id: format!("coreaudio:{device}"),
        name: "System output".into(),
        percent: percent(f32::from_bits(get(device, VOLUME)?)),
        muted: get(device, kAudioDevicePropertyMute).is_some_and(|v| v != 0),
    })
}

pub(super) fn set(id: &str, level: u8) -> bool {
    let Some(device) = output() else { return false };
    id == format!("coreaudio:{device}")
        && write(device, VOLUME, (f32::from(level) / 100.).to_bits())
        && (level == 0
            || get(device, kAudioDevicePropertyMute).unwrap_or(0) == 0
            || write(device, kAudioDevicePropertyMute, 0))
}
