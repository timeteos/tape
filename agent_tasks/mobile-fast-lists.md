# Mobile Fast Lists

## Goal

Remove the React Native warning:

```text
VirtualizedList: You have a large list that is slow to update
```

and make every mobile library view scroll smoothly with large libraries.

The long-term goal is the same as desktop `tape-ui`: fast scrolling on any view, with the UI rendering only the visible rows and with `tape-app` publishing only a useful window of app data. Desktop already does this with the GPUI `UniformList`; mobile must reach the same behavior through React Native primitives and the existing `tape-app` projection model.

## Current Architecture Context

`tape-app` is the shared application boundary. It owns the catalog projection, view models, commands, playback state, replication state, and row windows. Mobile should not bypass it or query the catalog directly.

Relevant shared code:

- `crates/tape-app/src/controller/state.rs`
  - `LIBRARY_TRACK_BUFFER_LEN` controls how many rows the app caches internally.
  - `LIBRARY_TRACK_PUBLISH_LEN` controls the minimum number of track rows published to UI.
  - `ProjectionState::requested_track_range` stores the mobile/desktop requested window.
- `crates/tape-app/src/controller/row_buffer.rs`
  - windowed row cache used by track views.
- `crates/tape-app/src/controller/commands.rs`
  - `AppCommand::SetLibraryTrackVisibleRange { start, end }` is the intended command for UI-visible track ranges.
- `crates/tape-app/src/controller/publish.rs`
  - `build_library_view_model` publishes `TrackData { total_count, visible_range, rows, ... }`.
- `crates/tape-mobile-bridge/src/dto/library.rs`
  - converts `TrackData` to `TrackDataDto` with `totalCount`, `visibleStart`, `visibleEnd`, and `rows`.
- `apps/mobile/src/tape/types.ts`
  - TypeScript mirror of the bridge DTOs.

Relevant desktop code:

- `crates/tape-ui/src/components/uniform_list.rs`
  - custom GPUI virtual list that computes visible range from scroll position and renders only `start..end`.
- `crates/tape-ui/src/components/track_list.rs`
  - renders track rows by index and calls the app when visible range changes.

Relevant mobile code:

- `apps/mobile/app/index.tsx`
  - currently uses `FlatList` over `trackData.rows`.
  - polls `getSnapshot()` every `SNAPSHOT_INTERVAL_MS`.
  - calls `setLibraryTrackVisibleRange(start, end)` only as a coarse "extend the end" behavior via `requestNextTrackWindow`.
  - defines `TrackRow`, `AvailabilityButton`, and `PlayerBar` inline in the same file.
- `apps/mobile/src/tape/client.ts`
  - mobile client commands, including `getSnapshot()` and `setLibraryTrackVisibleRange`.
- `apps/mobile/modules/tape-mobile-bridge/src/index.ts`
  - Expo module command exports.
- `crates/tape-mobile-bridge/src/commands.rs` and `src/android.rs`
  - native bridge commands.

## Problem To Solve

`FlatList` is virtualized, but that alone is not enough here. The current mobile screen still has several performance hazards:

- A full app snapshot is parsed and committed on a timer, even when the list rows did not materially change.
- `FlatList` receives a new `data` array whenever `trackData.rows` is replaced.
- `renderItem` is recreated from the parent render and captures changing closures/state.
- `TrackRow` is not memoized, so player/status/download updates can force row work.
- Mobile currently treats `trackData.rows` as an append-like page, while `tape-app` already supports a true visible range.
- The DTO carries `visibleStart` / `visibleEnd`, but mobile list rendering does not currently account for row indices relative to the global library index.

The fix should preserve the shared Rust architecture. Do not move catalog filtering, sorting, or row derivation into React Native.

## Recommended Implementation Direction

First make the current `FlatList` implementation professional before considering a different list library.

Use `FlatList` if it can meet the target with stable props. `VirtualizedList`, `SectionList`, FlashList, or RecyclerListView should only be introduced if profiling shows `FlatList` cannot handle the workload after fixing render stability and visible-range synchronization.

Concrete direction:

- Split mobile list rendering out of `apps/mobile/app/index.tsx` into dedicated components under `apps/mobile/src/components/` or `apps/mobile/src/tape/`.
- Make `TrackRow` a `React.memo` component with a custom comparison if needed.
- Make `AvailabilityButton` and separator components stable/memoized.
- Use `useCallback` for `renderItem`, `keyExtractor`, `getItemLayout`, `onViewableItemsChanged`, and row action handlers.
- Provide `getItemLayout` because track rows have stable height.
- Set explicit FlatList tuning props:
  - `initialNumToRender`
  - `maxToRenderPerBatch`
  - `windowSize`
  - `removeClippedSubviews`
  - `updateCellsBatchingPeriod`
  - `getItemLayout`
- Use `onViewableItemsChanged` or `onScroll` to request `setLibraryTrackVisibleRange(start, end)` from real visible indices, with overscan.
- Avoid calling `setLibraryTrackVisibleRange` on every scroll event. Debounce or only send when the requested range meaningfully changes.
- Do not use the global array index as the catalog index without accounting for `trackData.visibleStart`. The global index is `trackData.visibleStart + localIndex`.
- Keep the app-published row window bounded. If mobile needs placeholder spacer behavior for true arbitrary scrolling, implement it explicitly rather than growing `rows` forever.

If `FlatList` cannot represent the Rust window cleanly, implement a `VirtualizedList` adapter where:

- `getItemCount` returns `trackData.totalCount`.
- `getItem` maps a global index to a loaded row when it falls inside `visibleStart..visibleEnd`.
- unloaded rows render a fixed-height lightweight placeholder while the bridge asks `tape-app` for the needed range.

That adapter is acceptable only if the unloaded placeholder is stable-height and does not create visible layout jumps.

## Bridge And Snapshot Direction

The current polling snapshot loop may be good enough for the first pass, but the target architecture is subscription/event driven:

- `tape-app` already exposes separate watch channels for `player`, `library`, `tracklist`, `search`, `tags`, `status`, `replication`, and `library_info`.
- Desktop subscribes to these surfaces separately in `crates/tape-ui/src/root.rs`.
- Mobile currently reads a composed `AppDto` through `getSnapshotJson()`.

Do not block this task on building the full subscription bridge, but do not make list performance worse by depending on high-frequency full snapshots. If a small bridge improvement is needed, prefer a narrow `getLibrarySnapshotJson()` or library update event over adding more full-app polling.

## Do Not

- Do not move library sorting/filtering/searching into React Native.
- Do not fetch all tracks into JS to silence the warning.
- Do not increase `TRACK_WINDOW_SIZE` until the warning disappears by brute force.
- Do not disable warnings.
- Do not add list state to Rust that is really React Native scroll state.
- Do not make row components depend on the full `snapshot` object.
- Do not introduce a new list library unless the result is measurably better than a tuned `FlatList`.

## Acceptance Criteria

- The warning no longer appears during normal scrolling through a large library.
- Track rows do not re-render when only unrelated surfaces change, such as replication status or player position for another track.
- Scrolling quickly requests bounded visible ranges from `tape-app` and does not grow `trackData.rows` without limit.
- Tapping rows still preserves current behavior:
  - local track: play;
  - remote/missing track: prompt for download;
  - long press: select.
- Download status updates still change the affected row from `Download` / spinner to `Local`.
- The implementation is ready to reuse for album and artist views, even if the first slice only fixes track view.
- `cd apps/mobile && bunx tsc --noEmit` passes.
- `cd apps/mobile && bun run lint` passes.

## Suggested Verification

Use a database with enough tracks to reproduce the warning. Run:

```bash
cd apps/mobile
npx expo run:android
```

Then scroll the track list aggressively on the device and watch:

```bash
adb logcat -d -v time | rg -n "VirtualizedList|ReactNativeJS|TapeMobileBridge|tape-app" -C 2
```

If changing native bridge code, also run the relevant Rust and Gradle checks:

```bash
cargo check -p tape-mobile-bridge
cd apps/mobile && ./gradlew :tape-mobile-bridge:compileDebugKotlin
```
