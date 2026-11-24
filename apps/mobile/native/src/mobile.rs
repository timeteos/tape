use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use tape_app::TapeAppConfig;
use tape_player::Place;

use crate::commands::{MobileLibraryGroupBy, parse_collection_kind, parse_scope};
use crate::dto::StatsPeriodDto;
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
            // The platform's transport (ADR 0004): mdns-sd on Android, which
            // needs the Wi-Fi multicast lock held by the Kotlin side on most
            // phones; Bonjour on iOS.
            config.discovery = Some(tape_network::discovery::DiscoveryConfig::default());
            *slot = Some(Arc::new(open_android_app_shell(config, cache_path)?));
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
pub fn native_set_library_group_by(group_by: String) -> MobileBridgeResult<()> {
    run_catching("nativeSetLibraryGroupBy", || {
        let group_by = parse_group_by(group_by)?;
        with_bridge(|bridge| bridge.set_library_group_by(group_by))
    })
}

#[uniffi::export]
pub fn native_set_library_sort(
    group_by: String,
    attribute: String,
    ascending: bool,
) -> MobileBridgeResult<()> {
    run_catching("nativeSetLibrarySort", || {
        let group_by = parse_group_by(group_by)?;
        with_bridge(|bridge| bridge.set_library_sort(group_by, &attribute, ascending))
    })
}

#[uniffi::export]
pub fn native_close_page() -> MobileBridgeResult<()> {
    run_catching("nativeClosePage", || {
        with_bridge(|bridge| bridge.close_page())
    })
}

#[uniffi::export]
pub fn native_set_library_visible_range(start: i32, end: i32) -> MobileBridgeResult<()> {
    run_catching("nativeSetLibraryVisibleRange", || {
        let (start, end) = checked_range(start, end)?;
        with_bridge(|bridge| bridge.set_library_visible_range(start, end))
    })
}

#[uniffi::export]
pub fn native_set_selected_tags(tag_ids_json: Option<String>) -> MobileBridgeResult<()> {
    run_catching("nativeSetSelectedTags", || {
        let tag_ids = tag_ids_json.map(|json| {
            serde_json::from_str::<Vec<String>>(&json).map_err(|error| {
                MobileBridgeError::new(format!("parse selected tag ids failed: {error}"))
            })
        });
        let tag_ids = match tag_ids {
            Some(result) => Some(result?),
            None => None,
        };
        with_bridge(|bridge| bridge.set_selected_tags(tag_ids))
    })
}

#[uniffi::export]
pub fn native_set_local_only(local_only: bool) -> MobileBridgeResult<()> {
    run_catching("nativeSetLocalOnly", || {
        with_bridge(|bridge| bridge.set_local_only(local_only))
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
pub fn native_add_album_to_tag(tag_id: String, album_id: String) -> MobileBridgeResult<()> {
    run_catching("nativeAddAlbumToTag", || {
        with_bridge(|bridge| bridge.add_album_to_tag(tag_id, album_id))
    })
}

#[uniffi::export]
pub fn native_add_tracks_to_tag(tag_id: String, track_ids_json: String) -> MobileBridgeResult<()> {
    run_catching("nativeAddTracksToTag", || {
        let track_ids = serde_json::from_str::<Vec<String>>(&track_ids_json)
            .map_err(|error| MobileBridgeError::new(format!("parse track ids failed: {error}")))?;
        with_bridge(|bridge| bridge.add_tracks_to_tag(tag_id, track_ids))
    })
}

#[uniffi::export]
pub fn native_move_tracks_in_tag(
    tag_id: String,
    track_ids_json: String,
    side: String,
    anchor_track_id: String,
) -> MobileBridgeResult<()> {
    run_catching("nativeMoveTracksInTag", || {
        let track_ids = serde_json::from_str::<Vec<String>>(&track_ids_json)
            .map_err(|error| MobileBridgeError::new(format!("parse track ids failed: {error}")))?;
        with_bridge(|bridge| bridge.move_tracks_in_tag(tag_id, track_ids, &side, anchor_track_id))
    })
}

#[uniffi::export]
pub fn native_search(text: String) -> MobileBridgeResult<()> {
    run_catching("nativeSearch", || with_bridge(|bridge| bridge.search(text)))
}

#[uniffi::export]
pub fn native_show_home() -> MobileBridgeResult<()> {
    run_catching("nativeShowHome", || {
        with_bridge(|bridge| bridge.show_home())
    })
}

#[uniffi::export]
pub fn native_hide_home() -> MobileBridgeResult<()> {
    run_catching("nativeHideHome", || {
        with_bridge(|bridge| bridge.hide_home())
    })
}

#[uniffi::export]
pub fn native_show_album(album_id: String) -> MobileBridgeResult<()> {
    run_catching("nativeShowAlbum", || {
        with_bridge(|bridge| bridge.show_album(album_id))
    })
}

#[uniffi::export]
pub fn native_show_artist(artist_id: String) -> MobileBridgeResult<()> {
    run_catching("nativeShowArtist", || {
        with_bridge(|bridge| bridge.show_artist(artist_id))
    })
}

#[uniffi::export]
pub fn native_join_library(code: String) -> MobileBridgeResult<()> {
    run_catching("nativeJoinLibrary", || {
        with_bridge(|bridge| bridge.join_library(code))
    })
}

#[uniffi::export]
pub fn native_leave_library() -> MobileBridgeResult<()> {
    run_catching("nativeLeaveLibrary", || {
        with_bridge(|bridge| bridge.leave_library())
    })
}

#[uniffi::export]
pub fn native_play_track(track_id: String) -> MobileBridgeResult<()> {
    run_catching("nativePlayTrack", || {
        with_bridge(|bridge| bridge.play_track(track_id))
    })
}

#[uniffi::export]
pub fn native_play_view(random: bool) -> MobileBridgeResult<()> {
    run_catching("nativePlayView", || {
        with_bridge(|bridge| bridge.play_view(random))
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
        with_bridge(|bridge| bridge.toggle_playback())
    })
}

#[uniffi::export]
pub fn native_seek_playback(position_ms: f64) -> MobileBridgeResult<()> {
    run_catching("nativeSeekPlayback", || {
        let position_ms = checked_millis(position_ms)?;
        with_bridge(|bridge| bridge.seek_playback(position_ms))
    })
}

#[uniffi::export]
pub fn native_read_tracklist_page(
    tape_start: Option<f64>,
    added_start: f64,
) -> MobileBridgeResult<()> {
    run_catching("nativeReadTracklistPage", || {
        let tape_start = tape_start.map(checked_tracklist_index).transpose()?;
        let added_start = checked_tracklist_index(added_start)?;
        with_bridge(|bridge| bridge.read_tracklist_page(tape_start, added_start))
    })
}

#[uniffi::export]
pub fn native_activate_tracklist_entry(kind: String, index: f64) -> MobileBridgeResult<()> {
    run_catching("nativeActivateTracklistEntry", || {
        let place = tracklist_place(&kind, index)?;
        with_bridge(|bridge| bridge.activate_tracklist_entry(place))
    })
}

#[uniffi::export]
pub fn native_swap_tracklist_places(
    first_kind: String,
    first_index: f64,
    second_kind: String,
    second_index: f64,
) -> MobileBridgeResult<()> {
    run_catching("nativeSwapTracklistPlaces", || {
        let first = tracklist_place(&first_kind, first_index)?;
        let second = tracklist_place(&second_kind, second_index)?;
        with_bridge(|bridge| bridge.swap_tracklist_places(first, second))
    })
}

#[uniffi::export]
pub fn native_remove_queued_entry(index: f64) -> MobileBridgeResult<()> {
    run_catching("nativeRemoveQueuedEntry", || {
        let index = checked_tracklist_index(index)?;
        with_bridge(|bridge| bridge.remove_queued_entry(index))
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
pub fn native_listening_stats(period: String, back: f64) -> MobileBridgeResult<String> {
    run_catching("nativeListeningStats", || {
        let period = StatsPeriodDto::parse(&period)?;
        if !(0.0..=f64::from(u32::MAX)).contains(&back) || back.fract() != 0.0 {
            return Err(MobileBridgeError::new("Invalid listening period offset"));
        }
        to_json(&cloned_bridge()?.listening_stats(period, back as u32)?)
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
pub fn native_set_notification_preferences(
    download_errors: Option<bool>,
    now_playing: Option<bool>,
) -> MobileBridgeResult<()> {
    run_catching("nativeSetNotificationPreferences", || {
        with_bridge(|bridge| bridge.set_notification_preferences(download_errors, now_playing))
    })
}

#[uniffi::export]
pub fn native_next_track() -> MobileBridgeResult<()> {
    run_catching("nativeNextTrack", || {
        with_bridge(|bridge| bridge.next_track())
    })
}

#[uniffi::export]
pub fn native_previous_track() -> MobileBridgeResult<()> {
    run_catching("nativePreviousTrack", || {
        with_bridge(|bridge| bridge.previous_track())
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

fn checked_tracklist_index(value: f64) -> MobileBridgeResult<usize> {
    if !(0.0..=f64::from(u32::MAX)).contains(&value) || value.fract() != 0.0 {
        return Err(MobileBridgeError::new(format!(
            "invalid tracklist index: {value}"
        )));
    }
    Ok(value as usize)
}

fn tracklist_place(kind: &str, index: f64) -> MobileBridgeResult<Place> {
    let index = checked_tracklist_index(index)?;
    match kind {
        "tape" => Ok(Place::Tape(index)),
        "added" => Ok(Place::Added(index)),
        _ => Err(MobileBridgeError::new(format!(
            "unknown tracklist place: {kind}"
        ))),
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
