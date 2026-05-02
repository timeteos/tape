# Mobile Connection And Download Progress

## Goal

Show the mobile user the current connection state to the main node and expose live download progress for every download request.

The long-term goal is to support large downloads cleanly: requesting one album, one tag, or thousands of tracks should create a live task that the UI can follow, and Android should eventually be able to show a native notification with meaningful progress. This is not just a cosmetic spinner; it is part of making selective offline sync understandable and cancellable later.

## Current Architecture Context

`tape-app` owns replication state and already has a `ReplicationViewModel`:

- `crates/tape-app/src/view_models/replication.rs`
  - `ReplicationViewModel { connect, allow_connect, peers, active_tasks, last_error }`
- `crates/tape-app/src/view_models/peer.rs`
  - peer state displayed on desktop.
- `crates/tape-app/src/view_models/replication_task.rs`
  - `ReplicationTaskViewModel { id, kind, state, peer_id, progress, message }`
  - `ReplicationProgress { completed, total }`
- `crates/tape-app/src/controller/publish.rs`
  - publishes replication changes through a watch channel.
- `crates/tape-app/src/app_shell.rs`
  - exposes `subscribe_replication()` for desktop and includes replication in `AppShell::view()`.

Desktop already consumes this state:

- `crates/tape-ui/src/root.rs`
  - subscribes to `app_shell.subscribe_replication()`.
- `crates/tape-ui/src/components/window_header.rs`
  - derives the header status:
    - error -> `Needs attention`
    - active task -> `Working`
    - available peer -> `Connected`
    - known peer but unavailable -> `Offline`
    - no peer -> `Local`

Mobile already receives replication DTOs:

- `crates/tape-mobile-bridge/src/dto/replication.rs`
  - converts `ReplicationViewModel` into `ReplicationViewDto`.
- `apps/mobile/src/tape/types.ts`
  - has `PeerDto`, `PeerStatusDto`, `ReplicationTaskDto`, `ReplicationProgressDto`, and `ReplicationViewDto`.
- `apps/mobile/app/index.tsx`
  - currently shows connection state only during onboarding/discovery through `snapshot.replication.connect`.
  - does not show paired main-node state once the library is connected.
  - uses a local `pendingAction` spinner for track downloads.

Download implementation today:

- `apps/mobile/app/index.tsx`
  - `downloadTrack()` calls `tapeMobileClient.downloadTrackFromMainNode(trackId)`.
- `crates/tape-mobile-bridge/src/commands.rs`
  - forwards `download_track_from_main_node` to `AppShell`.
- `crates/tape-app/src/controller/commands.rs`
  - `start_download_from_main_node(track_ids)`:
    - probes the peer;
    - marks requested tracks as `BlobCacheStatus::Downloading`;
    - creates one `ReplicationTaskViewModel` with `progress.completed = 0` and `total = track_ids.len()`;
    - spawns a background blob transfer;
    - only updates task progress when the whole transfer finishes.
- `crates/tape-app/src/components.rs`
  - `BlobTransferService::request_download` returns `BlobDownloadSummary`.
  - `RustBlobTransferService` delegates to `ReplicationManager::download_tracks`.
- `crates/tape-replication/src/lib.rs`
  - `Replicator::download_track_blobs` loops over tracks and fetches blobs.
  - it has no progress callback for per-track or per-byte updates.
- `crates/tape-replication/src/manager.rs`
  - `fetch_database` already accepts a progress callback.
  - track blob download does not yet have an equivalent progress callback.

## Problem To Solve

The mobile app should not rely on a local action spinner to represent downloads. The authoritative state should come from `tape-app` replication tasks.

There are two related gaps:

1. Mobile has no persistent connected-library status once onboarding is complete.
2. Download tasks are only updated at start and finish, so the UI cannot show useful progress for large downloads and Android cannot build a live progress notification.

## Main-Node Connection State

Add a small connected-state surface to mobile using `snapshot.replication`.

Recommended UI behavior in `apps/mobile/app/index.tsx` or a new component:

- Show a compact connection/status line in the library header near the library name.
- Match desktop semantics from `window_header.rs` unless mobile needs shorter labels:
  - `Needs attention` when `snapshot.status.lastError` or `snapshot.replication.lastError` exists.
  - `Working` when `snapshot.replication.activeTasks` contains a running task.
  - `Connected` when any peer has `status === "available"`.
  - `Offline` when peers exist but none are available.
  - `Local` when there are no peers.
- Include the main peer name when available, for example `Connected to MacBook` or `Offline: MacBook`.
- Prefer `snapshot.replication.peers[0]` for now because current mobile downloads use the first paired peer as main node. Do not hard-code a device name.
- Surface `peer.lastError` or `replication.lastError` in a compact error area when present.

The first slice can be simple text. Avoid building a large settings/sync page in this task.

## Download Progress Model

Implement progress in the shared Rust layers first, then expose it through the existing replication view.

Recommended Rust direction:

- Add a progress event/callback type to `tape-replication` for blob downloads.
- Track both item progress and byte progress if the transport can expose byte totals without a large rewrite.
- At minimum, emit item progress after each track resolves:
  - downloaded;
  - already present;
  - missing on remote;
  - failed.
- Prefer a future-proof shape such as:

```rust
pub struct BlobDownloadProgress {
    pub completed_tracks: usize,
    pub total_tracks: usize,
    pub downloaded_tracks: usize,
    pub already_present_tracks: usize,
    pub missing_remote_blobs: usize,
    pub current_track_id: Option<TrackId>,
    pub received_bytes: Option<u64>,
    pub total_bytes: Option<u64>,
}
```

- Thread this callback through:
  - `crates/tape-replication/src/lib.rs`
    - `Replicator::download_tracks`
    - `Replicator::download_tracks_with_tag`
    - internal `download_track_blobs`
  - `crates/tape-replication/src/manager.rs`
    - `ReplicationManager::download_tracks`
    - `download_track_artwork` if useful
  - `crates/tape-app/src/components.rs`
    - `BlobDownloadRequest` or `BlobTransferService::request_download`
  - `crates/tape-app/src/controller/commands.rs`
    - send progress updates from the spawned download task to `replication_events_tx`.
  - `crates/tape-app/src/controller/mod.rs`
    - add a `ReplicationControllerEvent::DownloadTracksProgress`.
  - `crates/tape-app/src/controller/replication.rs`
    - update the matching `ReplicationTaskViewModel.progress` and `message` on every progress event.

Keep the existing `ReplicationTaskViewModel` as the UI-facing task model unless it becomes clearly insufficient. Add fields only when needed. A useful first version can update `progress.completed` and `progress.total` per completed track and put detail in `message`.

## Mobile UI Direction

Use `snapshot.replication.activeTasks` as the source of truth.

Recommended behavior:

- Show a compact active-download indicator in the library header or above the player bar.
- For a running `downloadTracks` task:
  - show `completed / total` when total is known;
  - show the task message;
  - optionally show a determinate progress bar.
- For completed/failed tasks:
  - show briefly or keep visible until superseded by the next snapshot; do not block the list.
- Track row availability should still use `track.availability`.
- The local `pendingAction === "download:<id>"` can remain only as immediate command feedback before the task appears. It should not be the long-lived progress source.

If Android native notifications are included in this task, keep them driven by the same replication task progress:

- Kotlin should not invent its own download model.
- Rust should emit progress through the bridge.
- Android notification can observe bridge/JS progress in a later slice, or a native callback can be added if that is cleaner.
- Use a stable operation/task id so notification updates replace the same notification instead of creating many notifications.

## Bridge Direction

The existing `getSnapshotJson()` path includes replication data, so the first UI slice can use polling.

The target architecture should be a mobile subscription/event bridge matching desktop:

- expose separate update streams for `replication`, `library`, `player`, etc.;
- avoid high-frequency full `AppDto` snapshots for progress updates;
- keep DTO conversion in `crates/tape-mobile-bridge/src/dto/`, not in `tape-app`.

Do not block per-track progress on the full subscription bridge. It is acceptable for a first slice to publish progress into `ReplicationViewDto` and let mobile polling render it, as long as the shared model is correct.

## Do Not

- Do not store download progress only in React Native state.
- Do not make Android/Kotlin own the actual blob download queue.
- Do not query SQLite directly from mobile UI to infer download progress.
- Do not create a separate mobile-only download task model that duplicates `ReplicationTaskViewModel`.
- Do not treat the one-track download spinner as sufficient; the design must scale to album/tag/thousands-of-tracks downloads.
- Do not mark the peer connected just because it was paired once. Use peer reachability/status from replication state.
- Do not make `DownloadTracksFinished` the only update point.

## Acceptance Criteria

- Connected mobile library screen shows main-node state: `Connected`, `Offline`, `Working`, `Needs attention`, or `Local`.
- The displayed state is derived from `snapshot.replication` and matches desktop semantics.
- Starting a download creates or updates a `downloadTracks` replication task visible in the mobile UI.
- Progress changes while a multi-track download is running, not only at the end.
- The same progress is available through `ReplicationViewDto` / `apps/mobile/src/tape/types.ts`.
- Track row availability still transitions to `Local` when the blob is present.
- Errors from unavailable peers or failed transfers are visible on mobile.
- Existing one-track prompt behavior remains unchanged: tapping a remote track asks for confirmation, confirmation starts the download, and playback requires tapping again after download completes.
- `cargo test -p tape-replication` passes if replication internals change.
- `cargo test -p tape-app` passes if app controller/task state changes.
- `cargo check -p tape-mobile-bridge` passes if DTO/bridge code changes.
- `cd apps/mobile && bunx tsc --noEmit` and `bun run lint` pass if mobile UI/types change.

## Suggested Verification

Use at least one local library where the Android device has many remote tracks.

Manual flow:

1. Start desktop/main node.
2. Start Android app.
3. Confirm the header shows `Connected` when the main node is reachable.
4. Stop the main node or disable network and confirm mobile moves to `Offline` or `Needs attention` after a peer probe.
5. Start a multi-track download and confirm progress increments while it is running.
6. Confirm completed tracks become `Local` without restarting the app.

Useful logs:

```bash
adb logcat -d -v time | rg -n "TapeMobileBridge|tape-app|tape-replication|download|Replication" -C 3
```

If native notification progress is added in the same slice, also inspect:

```bash
adb shell dumpsys notification --noredact | rg -n "Tape|download|media|progress|com.timo_obrecht.tape" -C 3
```
