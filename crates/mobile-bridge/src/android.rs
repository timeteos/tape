use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use jni::JNIEnv;
use jni::JavaVM;
use jni::objects::{GlobalRef, JClass, JObject, JString};
use jni::sys::{jboolean, jstring};
use tape_app::TapeAppConfig;

use crate::{
    MobileBridge, MobileBridgeError, MobileBridgeResult, commands::MobileLibraryGroupBy,
    open_android_app_shell,
};

static BRIDGE: OnceLock<Mutex<Option<MobileBridge>>> = OnceLock::new();

fn bridge_slot() -> &'static Mutex<Option<MobileBridge>> {
    BRIDGE.get_or_init(|| Mutex::new(None))
}

fn lock_bridge_slot() -> MutexGuard<'static, Option<MobileBridge>> {
    match bridge_slot().lock() {
        Ok(slot) => slot,
        Err(error) => {
            eprintln!("[tape-mobile-bridge] recovering poisoned mobile bridge lock");
            error.into_inner()
        }
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_expo_modules_tapemobilebridge_TapeMobileBridgeModule_nativeOpen(
    mut env: JNIEnv,
    _module: JObject,
    machine_id: JString,
    device_name: JString,
    db_path: JString,
    files_path: JString,
    cache_path: JString,
) {
    let result = run_catching("nativeOpen", || {
        // "android-<ANDROID_ID>": identifies this phone, not the device in a library.
        let machine_id = java_string(&mut env, &machine_id)?;
        let device_name = java_string(&mut env, &device_name)?;
        let db_path = PathBuf::from(java_string(&mut env, &db_path)?);
        let files_path = PathBuf::from(java_string(&mut env, &files_path)?);
        let cache_path = PathBuf::from(java_string(&mut env, &cache_path)?);
        eprintln!(
            "[tape-mobile-bridge] nativeOpen machine_id={} device_name={} db_path={} files_path={} cache_path={}",
            machine_id,
            device_name,
            db_path.display(),
            files_path.display(),
            cache_path.display()
        );

        let mut slot = lock_bridge_slot();

        if slot.is_none() {
            let mut config = TapeAppConfig::new(machine_id, db_path);
            config.device_name = device_name;
            config.files_path = files_path;
            config.network_port = Some(tape_network::lan::DEFAULT_PORT);
            // Needs a Wi-Fi multicast lock held by the Kotlin side to receive
            // announcements on most phones (ADR 0004).
            config.discovery = Some(tape_network::discovery::DiscoveryConfig::default());
            *slot = Some(open_android_app_shell(config, cache_path)?);
            eprintln!("[tape-mobile-bridge] nativeOpen completed");
        } else {
            eprintln!("[tape-mobile-bridge] nativeOpen skipped because bridge is already open");
        }

        Ok(())
    });

    throw_if_err(&mut env, result);
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_expo_modules_tapemobilebridge_TapeMobileBridgeModule_nativeGetSnapshot(
    mut env: JNIEnv,
    _class: JClass,
) -> jstring {
    json_result(&mut env, "nativeGetSnapshot", |bridge| {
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
    let result = run_catching("nativeSetSearchQuery", || {
        let query = java_string(&mut env, &query)?;
        with_bridge(|bridge| bridge.set_search_query(query))
    });
    throw_if_err(&mut env, result);
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_expo_modules_tapemobilebridge_TapeMobileBridgeModule_nativeSetLibraryGroupBy(
    mut env: JNIEnv,
    _class: JClass,
    group_by: JString,
) {
    let result = run_catching("nativeSetLibraryGroupBy", || {
        let group_by = java_string(&mut env, &group_by).and_then(parse_group_by)?;
        with_bridge(|bridge| bridge.set_library_group_by(group_by))
    });
    throw_if_err(&mut env, result);
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_expo_modules_tapemobilebridge_TapeMobileBridgeModule_nativeSetLibraryTrackVisibleRange(
    mut env: JNIEnv,
    _class: JClass,
    start: i32,
    end: i32,
) {
    let result = run_catching("nativeSetLibraryTrackVisibleRange", || {
        let (start, end) = checked_range(start, end)?;
        with_bridge(|bridge| bridge.set_library_track_visible_range(start, end))
    });
    throw_if_err(&mut env, result);
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_expo_modules_tapemobilebridge_TapeMobileBridgeModule_nativeSetSelectedTags(
    mut env: JNIEnv,
    _class: JClass,
    tag_ids_json: JObject,
) {
    let result = run_catching("nativeSetSelectedTags", || {
        let tag_ids = java_optional_string(&mut env, tag_ids_json)?.map(|json| {
            serde_json::from_str::<Vec<String>>(&json).map_err(|error| {
                MobileBridgeError::new(format!("parse selected tag ids failed: {error}"))
            })
        });
        let tag_ids = match tag_ids {
            Some(result) => Some(result?),
            None => None,
        };
        with_bridge(|bridge| bridge.set_selected_tags(tag_ids))
    });
    throw_if_err(&mut env, result);
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_expo_modules_tapemobilebridge_TapeMobileBridgeModule_nativeRefreshLibrary(
    mut env: JNIEnv,
    _class: JClass,
) {
    let result = run_catching("nativeRefreshLibrary", || {
        with_bridge(|bridge| bridge.refresh_library())
    });
    throw_if_err(&mut env, result);
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_expo_modules_tapemobilebridge_TapeMobileBridgeModule_nativeCreateLibrary(
    mut env: JNIEnv,
    _class: JClass,
    name: JString,
) {
    let result = run_catching("nativeCreateLibrary", || {
        let name = java_string(&mut env, &name)?;
        with_bridge(|bridge| bridge.create_library(name))
    });
    throw_if_err(&mut env, result);
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_expo_modules_tapemobilebridge_TapeMobileBridgeModule_nativeJoinLibrary(
    mut env: JNIEnv,
    _class: JClass,
    code: JString,
) {
    let result = run_catching("nativeJoinLibrary", || {
        let code = java_string(&mut env, &code)?;
        with_bridge(|bridge| bridge.join_library(code))
    });
    throw_if_err(&mut env, result);
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_expo_modules_tapemobilebridge_TapeMobileBridgeModule_nativeInviteDevice(
    mut env: JNIEnv,
    _class: JClass,
) {
    let result = run_catching("nativeInviteDevice", || {
        with_bridge(|bridge| bridge.invite_device())
    });
    throw_if_err(&mut env, result);
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_expo_modules_tapemobilebridge_TapeMobileBridgeModule_nativeCancelInvitation(
    mut env: JNIEnv,
    _class: JClass,
) {
    let result = run_catching("nativeCancelInvitation", || {
        with_bridge(|bridge| bridge.cancel_invitation())
    });
    throw_if_err(&mut env, result);
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_expo_modules_tapemobilebridge_TapeMobileBridgeModule_nativeRemoveDevice(
    mut env: JNIEnv,
    _class: JClass,
    device_id: JString,
) {
    let result = run_catching("nativeRemoveDevice", || {
        let device_id = java_string(&mut env, &device_id)?;
        with_bridge(|bridge| bridge.remove_device(device_id))
    });
    throw_if_err(&mut env, result);
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_expo_modules_tapemobilebridge_TapeMobileBridgeModule_nativeSelectTrack(
    mut env: JNIEnv,
    _class: JClass,
    track_id: JString,
) {
    let result = run_catching("nativeSelectTrack", || {
        let track_id = java_string(&mut env, &track_id)?;
        with_bridge(|bridge| bridge.select_track(track_id))
    });
    throw_if_err(&mut env, result);
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_expo_modules_tapemobilebridge_TapeMobileBridgeModule_nativePlayTrack(
    mut env: JNIEnv,
    _class: JClass,
    track_id: JString,
) {
    let result = run_catching("nativePlayTrack", || {
        let track_id = java_string(&mut env, &track_id)?;
        with_bridge(|bridge| bridge.play_track(track_id))
    });
    throw_if_err(&mut env, result);
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_expo_modules_tapemobilebridge_TapeMobileBridgeModule_nativeActivateTrackFromView(
    mut env: JNIEnv,
    _class: JClass,
    track_id: JString,
    shuffling: jboolean,
) {
    let result = run_catching("nativeActivateTrackFromView", || {
        let track_id = java_string(&mut env, &track_id)?;
        with_bridge(|bridge| bridge.activate_track_from_view(track_id, shuffling != 0))
    });
    throw_if_err(&mut env, result);
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_expo_modules_tapemobilebridge_TapeMobileBridgeModule_nativeTogglePlayback(
    mut env: JNIEnv,
    _class: JClass,
) {
    let result = run_catching("nativeTogglePlayback", || {
        with_bridge(|bridge| bridge.toggle_playback())
    });
    throw_if_err(&mut env, result);
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_expo_modules_tapemobilebridge_TapeMobileBridgeModule_nativeSeekPlayback(
    mut env: JNIEnv,
    _class: JClass,
    position_ms: f64,
) {
    let result = run_catching("nativeSeekPlayback", || {
        let position_ms = checked_millis(position_ms)?;
        with_bridge(|bridge| bridge.seek_playback(position_ms))
    });
    throw_if_err(&mut env, result);
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_expo_modules_tapemobilebridge_TapeMobileBridgeModule_nativeDownloadTrack(
    mut env: JNIEnv,
    _class: JClass,
    track_id: JString,
) {
    let result = run_catching("nativeDownloadTrack", || {
        let track_id = java_string(&mut env, &track_id)?;
        with_bridge(|bridge| bridge.download_track(track_id))
    });
    throw_if_err(&mut env, result);
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_expo_modules_tapemobilebridge_TapeMobileBridgeModule_nativeDownloadLibrary(
    mut env: JNIEnv,
    _class: JClass,
) {
    let result = run_catching("nativeDownloadLibrary", || {
        with_bridge(|bridge| bridge.download_library())
    });
    throw_if_err(&mut env, result);
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_expo_modules_tapemobilebridge_TapeMobileBridgeModule_nativeNextTrack(
    mut env: JNIEnv,
    _class: JClass,
) {
    let result = run_catching("nativeNextTrack", || {
        with_bridge(|bridge| bridge.next_track())
    });
    throw_if_err(&mut env, result);
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_expo_modules_tapemobilebridge_TapeMobileBridgeModule_nativePreviousTrack(
    mut env: JNIEnv,
    _class: JClass,
) {
    let result = run_catching("nativePreviousTrack", || {
        with_bridge(|bridge| bridge.previous_track())
    });
    throw_if_err(&mut env, result);
}

static OBSERVER_JNI: OnceLock<ObserverJniHandle> = OnceLock::new();

struct ObserverJniHandle {
    vm: JavaVM,
    module: GlobalRef,
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_expo_modules_tapemobilebridge_TapeMobileBridgeModule_nativeStartObserving(
    mut env: JNIEnv,
    module: JObject,
) {
    let result = run_catching("nativeStartObserving", || {
        let vm = env
            .get_java_vm()
            .map_err(|e| MobileBridgeError::new(format!("failed to get Java VM: {e}")))?;
        let module_ref = env
            .new_global_ref(module)
            .map_err(|e| MobileBridgeError::new(format!("failed to retain module ref: {e}")))?;
        let _ = OBSERVER_JNI.set(ObserverJniHandle {
            vm,
            module: module_ref,
        });

        let callback: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {
            let Some(handle) = OBSERVER_JNI.get() else {
                return;
            };
            let Ok(mut env) = handle.vm.attach_current_thread() else {
                eprintln!("[tape-mobile-bridge] observer: failed to attach JNI thread");
                return;
            };
            if let Err(err) =
                env.call_method(handle.module.as_obj(), "onSnapshotChanged", "()V", &[])
            {
                eprintln!("[tape-mobile-bridge] observer: onSnapshotChanged call failed: {err}");
            }
        });

        with_bridge(|bridge| {
            bridge.start_observing(callback);
            Ok(())
        })
    });
    throw_if_err(&mut env, result);
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_expo_modules_tapemobilebridge_TapeMobileBridgeModule_nativeStopObserving(
    mut env: JNIEnv,
    _class: JClass,
) {
    let result = run_catching("nativeStopObserving", || {
        with_bridge(|bridge| {
            bridge.stop_observing();
            Ok(())
        })
    });
    throw_if_err(&mut env, result);
}

fn with_bridge<T>(f: impl FnOnce(&MobileBridge) -> MobileBridgeResult<T>) -> MobileBridgeResult<T> {
    let slot = lock_bridge_slot();
    let bridge = slot
        .as_ref()
        .ok_or_else(|| MobileBridgeError::new("mobile bridge is not open"))?;
    f(bridge)
}

fn run_catching<T>(
    label: &str,
    f: impl FnOnce() -> MobileBridgeResult<T>,
) -> MobileBridgeResult<T> {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(result) => result,
        Err(payload) => {
            let reason = panic_message(&payload);
            eprintln!("[tape-mobile-bridge] panic in {label}: {reason}");
            Err(MobileBridgeError::new(format!(
                "panic in {label}: {reason}"
            )))
        }
    }
}

fn json_result(
    env: &mut JNIEnv,
    label: &str,
    f: impl FnOnce(&MobileBridge) -> MobileBridgeResult<String>,
) -> jstring {
    match run_catching(label, || with_bridge(f)).and_then(|json| {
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

fn java_optional_string(env: &mut JNIEnv, value: JObject) -> MobileBridgeResult<Option<String>> {
    if value.is_null() {
        return Ok(None);
    }

    let value = JString::from(value);
    java_string(env, &value).map(Some)
}

fn parse_group_by(value: String) -> MobileBridgeResult<MobileLibraryGroupBy> {
    match value.as_str() {
        "track" => Ok(MobileLibraryGroupBy::Track),
        "album" => Ok(MobileLibraryGroupBy::Album),
        "artist" => Ok(MobileLibraryGroupBy::Artist),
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
    eprintln!("[tape-mobile-bridge] throwing Java exception: {}", error);
    let _ = env.throw_new("java/lang/RuntimeException", error.to_string());
}

fn panic_message(payload: &Box<dyn std::any::Any + Send>) -> String {
    if let Some(message) = payload.downcast_ref::<&str>() {
        (*message).to_owned()
    } else if let Some(message) = payload.downcast_ref::<String>() {
        message.clone()
    } else {
        "non-string panic payload".to_owned()
    }
}
