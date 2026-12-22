use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use tape_app::TapeAppConfig;

use crate::commands::{parse_collection_kind, parse_scope};
use crate::dto::{StatsRangeDto, WidgetPlayerDto, WidgetTransport};
use crate::{MobileBridge, MobileBridgeError, MobileBridgeResult, open_android_app_shell};

static BRIDGE: OnceLock<Mutex<Option<Arc<MobileBridge>>>> = OnceLock::new();

fn bridge_slot() -> &'static Mutex<Option<Arc<MobileBridge>>> {
    BRIDGE.get_or_init(|| Mutex::new(None))
}

fn lock_bridge_slot() -> MutexGuard<'static, Option<Arc<MobileBridge>>> {
    match bridge_slot().lock() {
        Ok(slot) => slot,
        Err(error) => {
            log::warn!("recovering poisoned mobile bridge lock");
            error.into_inner()
        }
    }
}

#[uniffi::export]
pub fn native_open(
    machine_id: String,
    device_name: String,
    db_path: String,
    files_path: String,
    cache_path: String,
) -> MobileBridgeResult<()> {
    run_catching("nativeOpen", || {
        crate::logging::init();
        // "android-<ANDROID_ID>": identifies this phone, not the device in a library.
        let db_path = PathBuf::from(db_path);
        let files_path = PathBuf::from(files_path);
        let cache_path = PathBuf::from(cache_path);
        log::info!(
            "nativeOpen machine_id={} device_name={} db_path={} files_path={} cache_path={}",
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
            config.sync = true;
            // A phone shows about 12 rows of 64 dp, or 4 lines of 2 albums.
            config.rail_rows = 24;
            // Mobile pages in 128-row increments (256-384 row windows); starting
            // at 256 instead of desktop's 1024 cuts initial listing load ~4x.
            config.initial_window_rows = 256;
            // The platform's transport (ADR 0004): mdns-sd on Android, which
            // needs the Wi-Fi multicast lock held by the Kotlin side on most
            // phones; Bonjour on iOS.
            config.discovery = Some(tape_network::discovery::DiscoveryConfig::default());
            *slot = Some(Arc::new(open_android_app_shell(
                config,
                cache_path,
                tape_rendezvous::mobile::native_links(),
            )?));
            log::info!("nativeOpen completed");
        } else {
            log::info!("nativeOpen skipped because bridge is already open");
        }

        Ok(())
    })
}

#[uniffi::export]
pub fn native_get_snapshot() -> MobileBridgeResult<String> {
    run_catching("nativeGetSnapshot", || {
        with_bridge(|bridge| {
            serde_json::to_string(&bridge.snapshot()?).map_err(|error| {
                MobileBridgeError::new(format!("serialize snapshot failed: {error}"))
            })
        })
    })
}

#[uniffi::export]
pub fn native_dispatch_library(json: String) -> MobileBridgeResult<()> {
    run_catching("nativeDispatchLibrary", || {
        let command = serde_json::from_str(&json)
            .map_err(|error| MobileBridgeError::new(format!("invalid library command: {error}")))?;
        with_bridge(|bridge| bridge.dispatch_library(command))
    })
}

#[uniffi::export]
pub fn native_dispatch_playback(json: String) -> MobileBridgeResult<()> {
    run_catching("nativeDispatchPlayback", || {
        let command = serde_json::from_str(&json).map_err(|error| {
            MobileBridgeError::new(format!("invalid playback command: {error}"))
        })?;
        with_bridge(|bridge| bridge.dispatch_playback(command))
    })
}

#[uniffi::export]
pub fn native_create_tag(
    name: String,
    content_kind: Option<String>,
    content_id: Option<String>,
) -> MobileBridgeResult<()> {
    run_catching("nativeCreateTag", || {
        with_bridge(|bridge| bridge.create_tag(name, content_kind, content_id))
    })
}

#[uniffi::export]
pub fn native_rename_tag(tag_id: String, name: String) -> MobileBridgeResult<()> {
    run_catching("nativeRenameTag", || {
        with_bridge(|bridge| bridge.rename_tag(tag_id, name))
    })
}

#[uniffi::export]
pub fn native_delete_tag(tag_id: String) -> MobileBridgeResult<()> {
    run_catching("nativeDeleteTag", || {
        with_bridge(|bridge| bridge.delete_tag(tag_id))
    })
}

#[uniffi::export]
pub fn native_set_tag_description(
    tag_id: String,
    description: Option<String>,
) -> MobileBridgeResult<()> {
    run_catching("nativeSetTagDescription", || {
        with_bridge(|bridge| bridge.set_tag_description(tag_id, description))
    })
}

#[uniffi::export]
pub fn native_load_track_tags(track_id: String) -> MobileBridgeResult<()> {
    run_catching("nativeLoadTrackTags", || {
        with_bridge(|bridge| bridge.load_track_tags(track_id))
    })
}

#[uniffi::export]
pub fn native_toggle_track_tag(track_id: String, tag_id: String) -> MobileBridgeResult<()> {
    run_catching("nativeToggleTrackTag", || {
        with_bridge(|bridge| bridge.toggle_track_tag(track_id, tag_id))
    })
}

#[uniffi::export]
pub fn native_set_tag_image(tag_id: String, path: String) -> MobileBridgeResult<()> {
    run_catching("nativeSetTagImage", || {
        with_bridge(|bridge| bridge.set_tag_image(tag_id, path))
    })
}

/// The path of a new generated PNG.
#[uniffi::export]
pub fn native_generate_picture() -> MobileBridgeResult<String> {
    run_catching("nativeGeneratePicture", || {
        cloned_bridge()?.generate_picture()
    })
}

#[uniffi::export]
pub fn native_add_albums_to_tag(tag_id: String, album_ids_json: String) -> MobileBridgeResult<()> {
    run_catching("nativeAddAlbumsToTag", || {
        let album_ids = ids_from_json(&album_ids_json, "album")?;
        with_bridge(|bridge| bridge.add_albums_to_tag(tag_id, album_ids))
    })
}

#[uniffi::export]
pub fn native_add_artists_to_tag(
    tag_id: String,
    artist_ids_json: String,
) -> MobileBridgeResult<()> {
    run_catching("nativeAddArtistsToTag", || {
        let artist_ids = ids_from_json(&artist_ids_json, "artist")?;
        with_bridge(|bridge| bridge.add_artists_to_tag(tag_id, artist_ids))
    })
}

#[uniffi::export]
pub fn native_add_tracks_to_tag(tag_id: String, track_ids_json: String) -> MobileBridgeResult<()> {
    run_catching("nativeAddTracksToTag", || {
        let track_ids = ids_from_json(&track_ids_json, "track")?;
        with_bridge(|bridge| bridge.add_tracks_to_tag(tag_id, track_ids))
    })
}

#[uniffi::export]
pub fn native_remove_tracks_from_tag(
    tag_id: String,
    track_ids_json: String,
) -> MobileBridgeResult<()> {
    run_catching("nativeRemoveTracksFromTag", || {
        let track_ids = ids_from_json(&track_ids_json, "track")?;
        with_bridge(|bridge| bridge.remove_tracks_from_tag(tag_id, track_ids))
    })
}

/// A JSON array of ids, as JavaScript sends a list.
fn ids_from_json(json: &str, what: &str) -> MobileBridgeResult<Vec<String>> {
    serde_json::from_str::<Vec<String>>(json)
        .map_err(|error| MobileBridgeError::new(format!("parse {what} ids failed: {error}")))
}

#[uniffi::export]
pub fn native_move_tracks_in_tag(
    tag_id: String,
    track_ids_json: String,
    side: String,
    anchor_track_id: String,
) -> MobileBridgeResult<()> {
    run_catching("nativeMoveTracksInTag", || {
        let track_ids = ids_from_json(&track_ids_json, "track")?;
        with_bridge(|bridge| bridge.move_tracks_in_tag(tag_id, track_ids, &side, anchor_track_id))
    })
}

#[uniffi::export]
pub fn native_search(text: String) -> MobileBridgeResult<()> {
    run_catching("nativeSearch", || with_bridge(|bridge| bridge.search(text)))
}

#[uniffi::export]
pub fn native_record_search_history(kind: String, id: String) -> MobileBridgeResult<()> {
    run_catching("nativeRecordSearchHistory", || {
        with_bridge(|bridge| bridge.record_search_history(&kind, id))
    })
}

#[uniffi::export]
pub fn native_clear_search_history() -> MobileBridgeResult<()> {
    run_catching("nativeClearSearchHistory", || {
        with_bridge(|bridge| bridge.clear_search_history())
    })
}

#[uniffi::export]
pub fn native_join_library(code: String) -> MobileBridgeResult<()> {
    run_catching("nativeJoinLibrary", || {
        with_bridge(|bridge| bridge.join_library(code))
    })
}

#[uniffi::export]
pub fn native_create_library(name: String) -> MobileBridgeResult<()> {
    run_catching("nativeCreateLibrary", || {
        with_bridge(|bridge| bridge.create_library(name))
    })
}

#[uniffi::export]
pub fn native_leave_library() -> MobileBridgeResult<()> {
    run_catching("nativeLeaveLibrary", || {
        with_bridge(|bridge| bridge.leave_library())
    })
}

#[uniffi::export]
pub fn native_refresh_device_name() -> MobileBridgeResult<()> {
    run_catching("nativeRefreshDeviceName", || {
        with_bridge(|bridge| bridge.refresh_device_name())
    })
}

#[uniffi::export]
pub fn native_set_foreground(foreground: bool) -> MobileBridgeResult<()> {
    run_catching("nativeSetForeground", || {
        cloned_bridge()?.set_foreground(foreground)
    })
}

#[uniffi::export]
pub fn native_sync_now() -> MobileBridgeResult<()> {
    run_catching("nativeSyncNow", || with_bridge(|bridge| bridge.sync_now()))
}

#[uniffi::export]
pub fn native_invite_device() -> MobileBridgeResult<()> {
    run_catching("nativeInviteDevice", || {
        with_bridge(|bridge| bridge.invite_device())
    })
}

#[uniffi::export]
pub fn native_cancel_invitation() -> MobileBridgeResult<()> {
    run_catching("nativeCancelInvitation", || {
        with_bridge(|bridge| bridge.cancel_invitation())
    })
}

#[uniffi::export]
pub fn native_remove_device(device_id: String) -> MobileBridgeResult<()> {
    run_catching("nativeRemoveDevice", || {
        with_bridge(|bridge| bridge.remove_device(device_id))
    })
}

#[uniffi::export]
pub fn native_play_track(track_id: String) -> MobileBridgeResult<()> {
    run_catching("nativePlayTrack", || {
        with_bridge(|bridge| bridge.play_track(track_id))
    })
}

#[uniffi::export]
pub fn native_play_collection(kind: String, id: String, random: bool) -> MobileBridgeResult<()> {
    run_catching("nativePlayCollection", || {
        with_bridge(|bridge| bridge.play_collection(&kind, id, random))
    })
}

#[uniffi::export]
pub fn native_toggle_playback() -> MobileBridgeResult<()> {
    run_catching("nativeTogglePlayback", || {
        cloned_bridge()?.toggle_playback()
    })
}

#[uniffi::export]
pub fn native_clear_queue() -> MobileBridgeResult<()> {
    run_catching("nativeClearQueue", || {
        with_bridge(|bridge| bridge.clear_queue())
    })
}

#[uniffi::export]
pub fn native_clear_tracklist() -> MobileBridgeResult<()> {
    run_catching("nativeClearTracklist", || {
        with_bridge(|bridge| bridge.clear_tracklist())
    })
}

// Downloads. A scope is its kind and an id (see `commands::parse_scope`).

#[uniffi::export]
pub fn native_download(scope: String, id: String) -> MobileBridgeResult<()> {
    run_catching("nativeDownload", || {
        let scope = parse_scope(&scope, id)?;
        with_bridge(|bridge| bridge.download(scope))
    })
}

#[uniffi::export]
pub fn native_set_auto_download_library(keep: bool) -> MobileBridgeResult<()> {
    run_catching("nativeSetAutoDownloadLibrary", || {
        with_bridge(|bridge| bridge.set_auto_download_library(keep))
    })
}

#[uniffi::export]
pub fn native_set_auto_download_tag(tag_id: String, keep: bool) -> MobileBridgeResult<()> {
    run_catching("nativeSetAutoDownloadTag", || {
        with_bridge(|bridge| bridge.set_auto_download_tag(tag_id, keep))
    })
}

#[uniffi::export]
pub fn native_set_theme(theme: String) -> MobileBridgeResult<()> {
    run_catching("nativeSetTheme", || {
        with_bridge(|bridge| bridge.set_theme(&theme))
    })
}

#[uniffi::export]
pub fn native_set_rail_side(side: String) -> MobileBridgeResult<()> {
    run_catching("nativeSetRailSide", || {
        with_bridge(|bridge| bridge.set_rail_side(&side))
    })
}

/// The startup telemetry ping, once a library is open, with what only the
/// app knows: its version and build, the system's version, the screen's
/// density. Sent once per process; later calls do nothing.
#[uniffi::export]
pub fn native_send_startup_telemetry(
    app_version: String,
    os_version: String,
    display_scale: f32,
) -> MobileBridgeResult<()> {
    run_catching("nativeSendStartupTelemetry", || {
        with_bridge(|bridge| {
            bridge.send_startup_telemetry(tape_app::TelemetryClient {
                app_version,
                os_version: Some(os_version),
                display_scale: Some(display_scale),
                ..tape_app::TelemetryClient::default()
            });
            Ok(())
        })
    })
}

#[uniffi::export]
pub fn native_set_telemetry(on: bool) -> MobileBridgeResult<()> {
    run_catching("nativeSetTelemetry", || {
        with_bridge(|bridge| bridge.set_telemetry(on))
    })
}

/// The startup telemetry ping, as indented JSON.
#[uniffi::export]
pub fn native_telemetry_preview() -> MobileBridgeResult<String> {
    run_catching("nativeTelemetryPreview", || {
        let bridge = cloned_bridge()?;
        bridge.telemetry_preview()
    })
}

#[uniffi::export]
pub fn native_set_volume_normalization(on: bool) -> MobileBridgeResult<()> {
    run_catching("nativeSetVolumeNormalization", || {
        with_bridge(|bridge| bridge.set_volume_normalization(on))
    })
}

#[uniffi::export]
pub fn native_set_auto_download_margin(bytes: f64) -> MobileBridgeResult<()> {
    run_catching("nativeSetAutoDownloadMargin", || {
        const MAX_SAFE_INTEGER: f64 = 9_007_199_254_740_991.0;
        if !(0.0..=MAX_SAFE_INTEGER).contains(&bytes) || bytes.fract() != 0.0 {
            return Err(MobileBridgeError::new(format!(
                "invalid automatic download margin in bytes: {bytes}"
            )));
        }
        with_bridge(|bridge| bridge.set_auto_download_margin(bytes as u64))
    })
}

#[uniffi::export]
pub fn native_cancel_downloads(scope: String, id: String) -> MobileBridgeResult<()> {
    run_catching("nativeCancelDownloads", || {
        let scope = parse_scope(&scope, id)?;
        with_bridge(|bridge| bridge.cancel_downloads(scope))
    })
}

#[uniffi::export]
pub fn native_cancel_all_downloads() -> MobileBridgeResult<()> {
    run_catching("nativeCancelAllDownloads", || {
        with_bridge(|bridge| bridge.cancel_all_downloads())
    })
}

#[uniffi::export]
pub fn native_clear_download_failures() -> MobileBridgeResult<()> {
    run_catching("nativeClearDownloadFailures", || {
        with_bridge(|bridge| bridge.clear_download_failures())
    })
}

#[uniffi::export]
pub fn native_delete_tracks(scope: String, id: String) -> MobileBridgeResult<()> {
    run_catching("nativeDeleteTracks", || {
        let scope = parse_scope(&scope, id)?;
        with_bridge(|bridge| bridge.delete_tracks(scope))
    })
}

#[uniffi::export]
pub fn native_delete_files(scope: String, id: String) -> MobileBridgeResult<()> {
    run_catching("nativeDeleteFiles", || {
        let scope = parse_scope(&scope, id)?;
        with_bridge(|bridge| bridge.delete_files(scope))
    })
}

/// JSON: `DownloadPlanDto`.
#[uniffi::export]
pub fn native_plan_download(scope: String, id: String) -> MobileBridgeResult<String> {
    run_catching("nativePlanDownload", || {
        let scope = parse_scope(&scope, id)?;
        let bridge = cloned_bridge()?;
        to_json(&bridge.plan_download(scope)?)
    })
}

/// JSON: `RemovalPlanDto`.
#[uniffi::export]
pub fn native_plan_removal(scope: String, id: String) -> MobileBridgeResult<String> {
    run_catching("nativePlanRemoval", || {
        let scope = parse_scope(&scope, id)?;
        let bridge = cloned_bridge()?;
        to_json(&bridge.plan_removal(scope)?)
    })
}

/// JSON: `StorageDto`, by `album`, `artist` or `tag`.
#[uniffi::export]
pub fn native_storage(kind: String) -> MobileBridgeResult<String> {
    run_catching("nativeStorage", || {
        let kind = parse_collection_kind(&kind)?;
        let bridge = cloned_bridge()?;
        to_json(&bridge.storage(kind)?)
    })
}

#[uniffi::export]
pub fn native_listening_stats(range: String) -> MobileBridgeResult<String> {
    run_catching("nativeListeningStats", || {
        let range = StatsRangeDto::parse(&range)?;
        to_json(&cloned_bridge()?.listening_stats(range)?)
    })
}

fn to_json(value: &impl serde::Serialize) -> MobileBridgeResult<String> {
    serde_json::to_string(value)
        .map_err(|error| MobileBridgeError::new(format!("serialize failed: {error}")))
}

#[uniffi::export]
pub fn native_request_notification_permission() -> MobileBridgeResult<()> {
    run_catching("nativeRequestNotificationPermission", || {
        with_bridge(|bridge| bridge.request_notification_permission())
    })
}
#[uniffi::export]
pub fn native_refresh_notification_permission() -> MobileBridgeResult<()> {
    run_catching("nativeRefreshNotificationPermission", || {
        with_bridge(|bridge| bridge.refresh_notification_permission())
    })
}
#[uniffi::export]
pub fn native_set_notification_preferences(download_errors: bool) -> MobileBridgeResult<()> {
    run_catching("nativeSetNotificationPreferences", || {
        with_bridge(|bridge| bridge.set_notification_preferences(download_errors))
    })
}

#[uniffi::export]
pub fn native_next_track() -> MobileBridgeResult<()> {
    run_catching("nativeNextTrack", || cloned_bridge()?.next_track())
}

#[uniffi::export]
pub fn native_previous_track() -> MobileBridgeResult<()> {
    run_catching("nativePreviousTrack", || cloned_bridge()?.previous_track())
}

#[uniffi::export]
pub fn native_widget_transport(
    action: WidgetTransport,
) -> MobileBridgeResult<Option<WidgetPlayerDto>> {
    run_catching("nativeWidgetTransport", || {
        cloned_bridge()?.widget_transport(action)
    })
}

#[uniffi::export(with_foreign)]
pub trait WidgetPlayerObserver: Send + Sync {
    fn on_widget_player_changed(
        &self,
        player: Option<WidgetPlayerDto>,
    ) -> Result<(), MobileBridgeError>;
}

#[uniffi::export]
pub fn native_observe_widget_player(
    observer: Arc<dyn WidgetPlayerObserver>,
) -> MobileBridgeResult<()> {
    run_catching("nativeObserveWidgetPlayer", || {
        let callback = Arc::new(move |player: Option<WidgetPlayerDto>| {
            if let Err(error) = observer.on_widget_player_changed(player) {
                log::warn!("widget player observer failed: {error}");
            }
        });
        with_bridge(|bridge| {
            bridge.start_observing_widget_player(callback);
            Ok(())
        })
    })
}

#[uniffi::export(with_foreign)]
pub trait SnapshotObserver: Send + Sync {
    /// `json`: the whole state, or `{"patch": …}` (see `crate::observer`).
    fn on_snapshot_changed(&self, json: String) -> Result<(), MobileBridgeError>;
}

#[uniffi::export]
pub fn native_start_observing(observer: Arc<dyn SnapshotObserver>) -> MobileBridgeResult<()> {
    let callback = Arc::new(move |json: String| {
        if let Err(error) = observer.on_snapshot_changed(json) {
            log::warn!("snapshot observer failed: {error}");
        }
    });
    with_bridge(|bridge| {
        bridge.start_observing(callback);
        Ok(())
    })
}

#[uniffi::export]
pub fn native_stop_observing() -> MobileBridgeResult<()> {
    run_catching("nativeStopObserving", || {
        with_bridge(|bridge| {
            bridge.stop_observing();
            Ok(())
        })
    })
}

/// The bridge, for a call that waits for a read: it does not hold the slot
/// meanwhile.
fn cloned_bridge() -> MobileBridgeResult<Arc<MobileBridge>> {
    with_bridge(|bridge| Ok(Arc::clone(bridge)))
}

fn with_bridge<T>(
    f: impl FnOnce(&Arc<MobileBridge>) -> MobileBridgeResult<T>,
) -> MobileBridgeResult<T> {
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
            log::error!("panic in {label}: {reason}");
            Err(MobileBridgeError::new(format!(
                "panic in {label}: {reason}"
            )))
        }
    }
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

#[uniffi::export]
pub fn native_confirm_tracklist_replacement(
    request_id: String,
    replace: bool,
) -> MobileBridgeResult<()> {
    run_catching("nativeConfirmTracklistReplacement", || {
        with_bridge(|bridge| bridge.confirm_tracklist_replacement(request_id, replace))
    })
}

#[uniffi::export]
pub fn native_queue_source(kind: String, id: String, next: bool) -> MobileBridgeResult<()> {
    run_catching("nativeQueueSource", || {
        with_bridge(|bridge| bridge.queue_source(kind, id, next))
    })
}
