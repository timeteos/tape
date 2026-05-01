use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

use jni::JNIEnv;
use jni::objects::{JClass, JString};
use jni::sys::jstring;
use tape_app::{AppShellConfig, LibraryGroupBy};

use crate::{MobileBridge, MobileBridgeError, MobileBridgeResult};

static BRIDGE: OnceLock<Mutex<Option<MobileBridge>>> = OnceLock::new();

fn bridge_slot() -> &'static Mutex<Option<MobileBridge>> {
    BRIDGE.get_or_init(|| Mutex::new(None))
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_expo_modules_tapemobilebridge_TapeMobileBridgeModule_nativeOpen(
    mut env: JNIEnv,
    _class: JClass,
    device_id: JString,
    db_path: JString,
    files_path: JString,
) {
    let result = (|| {
        let device_id = java_string(&mut env, &device_id)?;
        let db_path = PathBuf::from(java_string(&mut env, &db_path)?);
        let files_path = PathBuf::from(java_string(&mut env, &files_path)?);

        let mut slot = bridge_slot()
            .lock()
            .map_err(|_| MobileBridgeError::new("mobile bridge lock poisoned"))?;

        if slot.is_none() {
            let mut config = AppShellConfig::new(device_id, db_path);
            config.files_path = files_path;
            *slot = Some(MobileBridge::open(config)?);
        }

        Ok(())
    })();

    throw_if_err(&mut env, result);
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_expo_modules_tapemobilebridge_TapeMobileBridgeModule_nativeGetSnapshot(
    mut env: JNIEnv,
    _class: JClass,
) -> jstring {
    json_result(&mut env, |bridge| {
        serde_json::to_string(&bridge.snapshot()?)
            .map_err(|error| MobileBridgeError::new(format!("serialize snapshot failed: {error}")))
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_expo_modules_tapemobilebridge_TapeMobileBridgeModule_nativeSetSearchQuery(
    mut env: JNIEnv,
    _class: JClass,
    query: JString,
) {
    let query = java_string(&mut env, &query);
    let result = query.and_then(|query| with_bridge(|bridge| bridge.set_search_query(query)));
    throw_if_err(&mut env, result);
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_expo_modules_tapemobilebridge_TapeMobileBridgeModule_nativeSetLibraryGroupBy(
    mut env: JNIEnv,
    _class: JClass,
    group_by: JString,
) {
    let group_by = java_string(&mut env, &group_by).and_then(parse_group_by);
    let result =
        group_by.and_then(|group_by| with_bridge(|bridge| bridge.set_library_group_by(group_by)));
    throw_if_err(&mut env, result);
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_expo_modules_tapemobilebridge_TapeMobileBridgeModule_nativeSetLibraryTrackVisibleRange(
    mut env: JNIEnv,
    _class: JClass,
    start: i32,
    end: i32,
) {
    let result = checked_range(start, end).and_then(|(start, end)| {
        with_bridge(|bridge| bridge.set_library_track_visible_range(start, end))
    });
    throw_if_err(&mut env, result);
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_expo_modules_tapemobilebridge_TapeMobileBridgeModule_nativeSelectTrack(
    mut env: JNIEnv,
    _class: JClass,
    track_id: JString,
) {
    let track_id = java_string(&mut env, &track_id);
    let result = track_id.and_then(|track_id| with_bridge(|bridge| bridge.select_track(track_id)));
    throw_if_err(&mut env, result);
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_expo_modules_tapemobilebridge_TapeMobileBridgeModule_nativePlayTrack(
    mut env: JNIEnv,
    _class: JClass,
    track_id: JString,
) {
    let track_id = java_string(&mut env, &track_id);
    let result = track_id.and_then(|track_id| with_bridge(|bridge| bridge.play_track(track_id)));
    throw_if_err(&mut env, result);
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_expo_modules_tapemobilebridge_TapeMobileBridgeModule_nativeTogglePlayback(
    mut env: JNIEnv,
    _class: JClass,
) {
    let result = with_bridge(|bridge| bridge.toggle_playback());
    throw_if_err(&mut env, result);
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_expo_modules_tapemobilebridge_TapeMobileBridgeModule_nativeSeekPlayback(
    mut env: JNIEnv,
    _class: JClass,
    position_ms: f64,
) {
    let result = checked_millis(position_ms)
        .and_then(|position_ms| with_bridge(|bridge| bridge.seek_playback(position_ms)));
    throw_if_err(&mut env, result);
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_expo_modules_tapemobilebridge_TapeMobileBridgeModule_nativeDownloadTrackFromMainNode(
    mut env: JNIEnv,
    _class: JClass,
    track_id: JString,
) {
    let track_id = java_string(&mut env, &track_id);
    let result = track_id
        .and_then(|track_id| with_bridge(|bridge| bridge.download_track_from_main_node(track_id)));
    throw_if_err(&mut env, result);
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_expo_modules_tapemobilebridge_TapeMobileBridgeModule_nativeStartLibraryDiscovery(
    mut env: JNIEnv,
    _class: JClass,
) {
    let result = with_bridge(|bridge| bridge.start_library_discovery());
    throw_if_err(&mut env, result);
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_expo_modules_tapemobilebridge_TapeMobileBridgeModule_nativeSubmitPairingCode(
    mut env: JNIEnv,
    _class: JClass,
    code: JString,
) {
    let code = java_string(&mut env, &code);
    let result = code.and_then(|code| with_bridge(|bridge| bridge.submit_pairing_code(code)));
    throw_if_err(&mut env, result);
}

fn with_bridge<T>(f: impl FnOnce(&MobileBridge) -> MobileBridgeResult<T>) -> MobileBridgeResult<T> {
    let slot = bridge_slot()
        .lock()
        .map_err(|_| MobileBridgeError::new("mobile bridge lock poisoned"))?;
    let bridge = slot
        .as_ref()
        .ok_or_else(|| MobileBridgeError::new("mobile bridge is not open"))?;
    f(bridge)
}

fn json_result(
    env: &mut JNIEnv,
    f: impl FnOnce(&MobileBridge) -> MobileBridgeResult<String>,
) -> jstring {
    match with_bridge(f).and_then(|json| {
        env.new_string(json)
            .map_err(|error| MobileBridgeError::new(format!("create Java string failed: {error}")))
    }) {
        Ok(value) => value.into_raw(),
        Err(error) => {
            throw_error(env, error);
            std::ptr::null_mut()
        }
    }
}

fn java_string(env: &mut JNIEnv, value: &JString) -> MobileBridgeResult<String> {
    env.get_string(value)
        .map(|value| value.into())
        .map_err(|error| MobileBridgeError::new(format!("read Java string failed: {error}")))
}

fn parse_group_by(value: String) -> MobileBridgeResult<LibraryGroupBy> {
    match value.as_str() {
        "track" => Ok(LibraryGroupBy::Track),
        "album" => Ok(LibraryGroupBy::Album),
        "artist" => Ok(LibraryGroupBy::Artist),
        other => Err(MobileBridgeError::new(format!(
            "unknown library group: {other}"
        ))),
    }
}

fn checked_range(start: i32, end: i32) -> MobileBridgeResult<(u32, u32)> {
    if start < 0 || end < 0 || end < start {
        return Err(MobileBridgeError::new(format!(
            "invalid visible range {start}..{end}"
        )));
    }

    Ok((start as u32, end as u32))
}

fn checked_millis(value: f64) -> MobileBridgeResult<u64> {
    if !value.is_finite() || value < 0.0 {
        return Err(MobileBridgeError::new(format!(
            "invalid playback position: {value}"
        )));
    }

    Ok(value.round() as u64)
}

fn throw_if_err(env: &mut JNIEnv, result: MobileBridgeResult<()>) {
    if let Err(error) = result {
        throw_error(env, error);
    }
}

fn throw_error(env: &mut JNIEnv, error: MobileBridgeError) {
    let _ = env.throw_new("java/lang/RuntimeException", error.to_string());
}
