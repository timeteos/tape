package expo.modules.tapemobilebridge

import uniffi.tapemobile.*
import android.os.SystemClock
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import androidx.core.os.bundleOf
import com.facebook.react.uimanager.RootView
import androidx.mediarouter.app.SystemOutputSwitcherDialogController
import expo.modules.kotlin.modules.Module
import expo.modules.kotlin.modules.ModuleDefinition

/** JavaScript sees Rust's error message as before, not the generated class. */
internal inline fun <T> bridge(block: () -> T): T =
    try {
        block()
    } catch (error: MobileBridgeException.Failure) {
        throw RuntimeException(error.reason)
    }

class TapeMobileBridgeModule : Module() {
    override fun definition() = ModuleDefinition {
        Name("TapeMobileBridge")

        View(TrackPage::class) {
            Events("onTrackTouch")
            Prop("labels") { view: TrackPage, value: List<TrackLabel> -> view.labels = value }
            Prop("palette") { view: TrackPage, value: TrackPageColors -> view.palette = value }
        }

        Events("onSnapshotChanged")
        OnStartObserving {
            bridge {
                ensureOpen()
                nativeStartObserving(object : SnapshotObserver {
                    override fun onSnapshotChanged(json: String) {
                        this@TapeMobileBridgeModule.sendEvent("onSnapshotChanged", bundleOf("json" to json))
                    }
                })
            }
        }

        OnStopObserving {
            bridge { nativeStopObserving() }
        }

        AsyncFunction("getSnapshot") { bridge { ensureOpen(); nativeGetSnapshot() } }
        AsyncFunction("dispatchLibrary") { json: String ->
            bridge { ensureOpen(); nativeDispatchLibrary(json) }
        }
        AsyncFunction("dispatchPlayback") { json: String ->
            bridge { ensureOpen(); nativeDispatchPlayback(json) }
        }
        AsyncFunction("createTag") { name: String, contentKind: String?, contentId: String? ->
            bridge { ensureOpen(); nativeCreateTag(name, contentKind, contentId) }
        }
        AsyncFunction("renameTag") { tagId: String, name: String ->
            bridge { ensureOpen(); nativeRenameTag(tagId, name) }
        }
        AsyncFunction("deleteTag") { tagId: String ->
            bridge { ensureOpen(); nativeDeleteTag(tagId) }
        }
        AsyncFunction("setTagDescription") { tagId: String, description: String? ->
            bridge { ensureOpen(); nativeSetTagDescription(tagId, description) }
        }
        AsyncFunction("loadTrackTags") { trackId: String ->
            bridge { ensureOpen(); nativeLoadTrackTags(trackId) }
        }
        AsyncFunction("toggleTrackTag") { trackId: String, tagId: String ->
            bridge { ensureOpen(); nativeToggleTrackTag(trackId, tagId) }
        }
        AsyncFunction("setTagImage") { tagId: String, path: String ->
            bridge { ensureOpen(); nativeSetTagImage(tagId, path) }
        }
        AsyncFunction("generatePicture") { bridge { ensureOpen(); nativeGeneratePicture() } }
        AsyncFunction("addAlbumsToTag") { tagId: String, albumIdsJson: String ->
            bridge { ensureOpen(); nativeAddAlbumsToTag(tagId, albumIdsJson) }
        }
        AsyncFunction("addArtistsToTag") { tagId: String, artistIdsJson: String ->
            bridge { ensureOpen(); nativeAddArtistsToTag(tagId, artistIdsJson) }
        }
        AsyncFunction("addTracksToTag") { tagId: String, trackIdsJson: String ->
            bridge { ensureOpen(); nativeAddTracksToTag(tagId, trackIdsJson) }
        }
        AsyncFunction("removeTracksFromTag") { tagId: String, trackIdsJson: String ->
            bridge { ensureOpen(); nativeRemoveTracksFromTag(tagId, trackIdsJson) }
        }
        AsyncFunction("moveTracksInTag") { tagId: String, trackIdsJson: String, side: String, anchorTrackId: String ->
            bridge { ensureOpen(); nativeMoveTracksInTag(tagId, trackIdsJson, side, anchorTrackId) }
        }
        AsyncFunction("search") { text: String -> bridge { ensureOpen(); nativeSearch(text) } }
        AsyncFunction("recordSearchHistory") { kind: String, id: String ->
            bridge { ensureOpen(); nativeRecordSearchHistory(kind, id) }
        }
        AsyncFunction("clearSearchHistory") { bridge { ensureOpen(); nativeClearSearchHistory() } }
        AsyncFunction("playTrack") { trackId: String -> bridge { ensureOpen(); nativePlayTrack(trackId) } }
        AsyncFunction("queueSource") { kind: String, id: String, next: Boolean ->
            bridge { ensureOpen(); nativeQueueSource(kind, id, next) }
        }
        AsyncFunction("confirmTracklistReplacement") { requestId: String, replace: Boolean ->
            bridge { ensureOpen(); nativeConfirmTracklistReplacement(requestId, replace) }
        }
        AsyncFunction("playCollection") { kind: String, id: String, random: Boolean ->
            bridge { ensureOpen(); nativePlayCollection(kind, id, random) }
        }
        AsyncFunction("togglePlayback") { bridge { ensureOpen(); nativeTogglePlayback() } }
        AsyncFunction("clearQueue") { bridge { ensureOpen(); nativeClearQueue() } }
        AsyncFunction("clearTracklist") { bridge { ensureOpen(); nativeClearTracklist() } }
        AsyncFunction("joinLibrary") { code: String -> bridge { ensureOpen(); nativeJoinLibrary(code) } }
        AsyncFunction("createLibrary") { name: String -> bridge { ensureOpen(); nativeCreateLibrary(name) } }
        AsyncFunction("leaveLibrary") { bridge { ensureOpen(); nativeLeaveLibrary() } }
        AsyncFunction("refreshDeviceName") { bridge { ensureOpen(); nativeRefreshDeviceName() } }
        AsyncFunction("setForeground") { foreground: Boolean ->
            bridge { ensureOpen(); nativeSetForeground(foreground) }
        }
        AsyncFunction("syncNow") { bridge { ensureOpen(); nativeSyncNow() } }
        AsyncFunction("inviteDevice") { bridge { ensureOpen(); nativeInviteDevice() } }
        AsyncFunction("cancelInvitation") { bridge { ensureOpen(); nativeCancelInvitation() } }
        AsyncFunction("removeDevice") { deviceId: String -> bridge { ensureOpen(); nativeRemoveDevice(deviceId) } }
        AsyncFunction("download") { scope: String, id: String -> bridge { ensureOpen(); nativeDownload(scope, id) } }
        AsyncFunction("setAutoDownloadLibrary") { keep: Boolean ->
            bridge { ensureOpen(); nativeSetAutoDownloadLibrary(keep) }
        }
        AsyncFunction("setAutoDownloadTag") { tagId: String, keep: Boolean ->
            bridge { ensureOpen(); nativeSetAutoDownloadTag(tagId, keep) }
        }
        AsyncFunction("setTheme") { theme: String -> bridge { ensureOpen(); nativeSetTheme(theme) } }
        AsyncFunction("setRailSide") { side: String -> bridge { ensureOpen(); nativeSetRailSide(side) } }
        AsyncFunction("setVolumeNormalization") { on: Boolean -> bridge { ensureOpen(); nativeSetVolumeNormalization(on) } }
        AsyncFunction("setTelemetry") { on: Boolean -> bridge { ensureOpen(); nativeSetTelemetry(on) } }
        Function("appVersion") {
            TapeMobileRuntime.appVersion(requireNotNull(appContext.reactContext))
        }
        AsyncFunction("recentLog") { nativeRecentLog() }
        AsyncFunction("telemetryPreview") { bridge { ensureOpen(); nativeTelemetryPreview() } }
        AsyncFunction("setAutoDownloadMargin") { bytes: Double -> bridge { ensureOpen(); nativeSetAutoDownloadMargin(bytes) } }
        AsyncFunction("cancelDownloads") { scope: String, id: String -> bridge { ensureOpen(); nativeCancelDownloads(scope, id) } }
        AsyncFunction("cancelAllDownloads") { bridge { ensureOpen(); nativeCancelAllDownloads() } }
        AsyncFunction("clearDownloadFailures") { bridge { ensureOpen(); nativeClearDownloadFailures() } }
        AsyncFunction("deleteTracks") { scope: String, id: String -> bridge { ensureOpen(); nativeDeleteTracks(scope, id) } }
        AsyncFunction("deleteFiles") { scope: String, id: String -> bridge { ensureOpen(); nativeDeleteFiles(scope, id) } }
        AsyncFunction("planDownload") { scope: String, id: String -> bridge { ensureOpen(); nativePlanDownload(scope, id) } }
        AsyncFunction("planRemoval") { scope: String, id: String -> bridge { ensureOpen(); nativePlanRemoval(scope, id) } }
        AsyncFunction("storage") { kind: String -> bridge { ensureOpen(); nativeStorage(kind) } }
        AsyncFunction("listeningStats") { range: String ->
            bridge { ensureOpen(); nativeListeningStats(range) }
        }
        AsyncFunction("requestNotificationPermission") { bridge { ensureOpen(); nativeRequestNotificationPermission() } }
        AsyncFunction("refreshNotificationPermission") { bridge { ensureOpen(); nativeRefreshNotificationPermission() } }
        AsyncFunction("setNotificationPreferences") { downloadErrors: Boolean ->
            bridge { ensureOpen(); nativeSetNotificationPreferences(downloadErrors) }
        }
        AsyncFunction("nextTrack") { bridge { ensureOpen(); nativeNextTrack() } }
        AsyncFunction("previousTrack") { bridge { ensureOpen(); nativePreviousTrack() } }
        // The system's output switcher (Bluetooth, Cast, the phone), as the
        // media notification opens it; Bluetooth settings before Android 11.
        Function("showOutputSwitcher") {
            val context = appContext.currentActivity ?: appContext.reactContext
                ?: throw IllegalStateException("React context is not available")
            SystemOutputSwitcherDialogController.showDialog(context)
        }
        Function("radioState") { radio: String ->
            val context = appContext.reactContext ?: throw IllegalStateException("React context is not available")
            Radios.state(context, radio)
        }
        Function("showRadioScreen") { radio: String ->
            val activity = appContext.currentActivity ?: throw IllegalStateException("Tape is not on screen")
            Radios.show(activity, radio)
        }
        // A popup opens in its own window, while the finger that opened it
        // still drives the app's: cancel that touch, so nothing behind moves.
        // The rest of the gesture comes without a down and goes to no view.
        Function("cancelTouches") {
            val activity = appContext.currentActivity
            activity?.runOnUiThread {
                val decor = activity.window.decorView
                val now = SystemClock.uptimeMillis()
                val cancel = MotionEvent.obtain(now, now, MotionEvent.ACTION_CANCEL, 0f, 0f, 0)
                // JavaScript drops a cancel whose down time is not its touch's:
                // its root view cancels the touch it holds, as when a scroll
                // view takes the gesture, and ignores the rest of it.
                findRootView(decor)?.onChildStartedNativeGesture(null, cancel)
                // The native views: scroll views, gesture handlers.
                decor.dispatchTouchEvent(cancel)
                cancel.recycle()
            }
            null
        }
    }

    /** React's root view in `view`'s tree: the one that sends touches to JavaScript. */
    private fun findRootView(view: View): RootView? {
        if (view is RootView) return view
        if (view !is ViewGroup) return null
        for (index in 0 until view.childCount) {
            findRootView(view.getChildAt(index))?.let { return it }
        }
        return null
    }

    private fun ensureOpen() {
        val context = appContext.reactContext
            ?: throw IllegalStateException("React context is not available")
        TapeMobileRuntime.ensureOpen(context, appContext)
    }
}
