# Performance & Architecture

## Rendering Pipeline Overview

```
┌─────────────────────────────────────────────────────────────┐
│  Rust (tape-app / TapeApp)                                 │
│                                                             │
│  ┌─────────────┐    ┌──────────────┐    ┌───────────────┐  │
│  │ Command Loop│◄───│ mpsc channel │◄───│ JNI bridge    │  │
│  │ (tokio task)│    └──────────────┘    └───────────────┘  │
│  └──────┬──────┘                                            │
│         │ processes commands, updates state                  │
│         ▼                                                   │
│  ┌──────────────────────────────────────┐                   │
│  │ watch::Sender<T> (one per view model)│                   │
│  │  - library_view                      │                   │
│  │  - player_view                       │                   │
│  │  - tracklist_view                    │                   │
│  │  - search_view, status_view, etc.    │                   │
│  └──────────────┬───────────────────────┘                   │
│                 │ publish new view model                     │
│                 ▼                                            │
│  ┌──────────────────────────────────────┐                   │
│  │ Observer Thread (snapshot-observer)   │                   │
│  │  - tokio select! on all watch Rx     │                   │
│  │  - 16ms debounce                     │                   │
│  │  - calls JNI callback on change      │                   │
│  └──────────────┬───────────────────────┘                   │
└─────────────────┼───────────────────────────────────────────┘
                  │ JNI: module.onSnapshotChanged()
                  ▼
┌─────────────────────────────────────────────────────────────┐
│  Kotlin (TapeMobileBridgeModule — Expo Module)              │
│                                                             │
│  onSnapshotChanged() → sendEvent("onSnapshotChanged")       │
│                                                             │
│  AsyncFunction("getSnapshot") → JNI nativeGetSnapshot()     │
│    → Rust: shell.view() → serialize to JSON → return        │
│                                                             │
│  AsyncFunction("setLibraryTrackVisibleRange") → JNI         │
│    → Rust: shell.send(SetLibraryTrackVisibleRange)          │
│    → returns immediately (fire-and-forget)                   │
└─────────────────┬───────────────────────────────────────────┘
                  │ Expo event bridge
                  ▼
┌─────────────────────────────────────────────────────────────┐
│  JavaScript (React Native — Hermes)                         │
│                                                             │
│  useEvent(TapeMobileBridgeNativeModule, "onSnapshotChanged")│
│    → triggers refreshSnapshot()                             │
│    → await getSnapshot() (35-50ms in steady state)          │
│    → JSON.parse → setSnapshot(state)                        │
│    → React reconciliation                                   │
│    → FlashList recycles cells with new data                 │
└─────────────────────────────────────────────────────────────┘
```

## Data Flow for a Scroll Event

1. **User scrolls** → FlashList fires `onViewableItemsChanged`
2. **JS calculates** needed range (visible items ± 200 overscan), clamped to `[0, totalCount]`
3. **Dedup check**: skip if range fits within `lastRequestedRange ± 50` margin or current backend window ± 50 margin
4. **Bridge call**: `setLibraryTrackVisibleRange(start, end)` → Kotlin → JNI → Rust
5. **Rust enqueues** `AppCommand::SetLibraryTrackVisibleRange` into mpsc channel, returns immediately (~1ms)
6. **Rust command loop** processes it:
   - Computes publish range (at least `LIBRARY_TRACK_PUBLISH_LEN=128` rows, or larger if requested range is bigger)
   - Checks if buffer already covers the range (`buffer_hit=true` → skip DB query)
   - If cache miss: queries catalog, loads pages into `WindowedRowBuffer` (buffer size = 1024 rows)
   - Updates `watch::Sender<LibraryViewModel>` with new rows
7. **Observer thread** detects change on `watch::Receiver`, waits 16ms debounce, calls JNI `onSnapshotChanged()`
8. **Expo sends event** to JS thread
9. **JS `refreshSnapshot()`** calls `getSnapshot()` → Rust serializes entire `AppDto` to JSON → returns to JS
10. **React re-renders** → FlashList diffs and recycles cells

**Total latency (buffer hit):** ~30-60ms from scroll to pixels updated
**Total latency (cache miss):** ~100-300ms (includes DB query)

## Key Constants

| Constant | Value | Location | Purpose |
|----------|-------|----------|---------|
| `LIBRARY_TRACK_PUBLISH_LEN` | 128 | `tape-app/controllers/state.rs` | Minimum rows published per view update |
| `LIBRARY_TRACK_BUFFER_LEN` | 1024 | `tape-app/controllers/state.rs` | Max rows cached in memory |
| Observer debounce | 16ms | `tape-mobile-bridge/commands.rs` | Coalesce rapid view model changes |
| `drawDistance` | 3000px | `VirtualizedTrackList.tsx` | FlashList pre-renders cells this far ahead |
| Overscan | ±200 items | `VirtualizedTrackList.tsx` | Extra range requested beyond visible items |
| Dedup margin | 50 items | `app/index.tsx` | Skip redundant range requests |
| `viewabilityConfig.minimumViewTime` | 200ms | `VirtualizedTrackList.tsx` | Minimum time before reporting viewable items |

## Performance Characteristics

### What's Fast
- **Rust view model reads** (`shell.view()`): Clone of watch channel value — O(1), no locking
- **Buffer hits**: When scrolling within the 1024-row buffer, no DB queries — just shifts the publish window
- **FlashList cell recycling**: Reuses native views instead of mounting/unmounting React components
- **Memo comparator**: Row components only re-render when actual track field values change (not on every snapshot)
- **Ref-based callbacks**: `onPlay`, `onDownload`, `onSelect` are stored in refs — never cause child re-renders

### What's Slow
- **Initial snapshot** (~350-500ms): First `getSnapshot()` after app start triggers cold DB queries + full serialization
- **JSON serialization/parsing**: For 355 rows, ~35ms. Will scale linearly — at 10k rows this becomes the bottleneck
- **Full snapshot on every change**: Even if only the player position changed, we serialize the entire app state. Future optimization: granular subscriptions per view model section.

### Potential Bottlenecks at Scale (10k+ tracks)

1. **JSON payload size**: 10k `TrackRowDto` objects ≈ 3-5MB JSON. Parsing alone will take 200-500ms.
   - Fix: Only publish the windowed subset (already done via `visibleStart/visibleEnd`), never request full range.
2. **`listData` array allocation**: `useMemo` builds a new Array(10000) on every snapshot change.
   - Fix: Use FlashList's `getItemType` + sparse data approach instead of materializing placeholders.
3. **React reconciliation**: Even with memo, changing `data` prop on FlashList triggers internal diffing.
   - Fix: Keep `data` reference stable when only the window shifted (structural sharing).

## Debugging Checklist

### "I see blank cells during fast scroll"

1. Check if they show "Loading #N..." text → **placeholder** (data not loaded from Rust)
2. If completely blank → **FlashList render lag** (cells not recycled fast enough)
3. For (1): Check logs for range requests, verify window covers needed indices
4. For (2): Increase `drawDistance`, build in release mode (`npx expo run:android --variant release`), simplify row component

### "List feels laggy / janky"

1. Check `[Perf] getSnapshot took Xms` — if >100ms, serialization is the bottleneck
2. Check frequency of `[Tape] requesting range` — if spamming, dedup margin is too small
3. Run in release mode — debug Hermes is 5-10x slower than optimized
4. Enable GPU profiling bars: Settings → Developer Options → Profile GPU rendering → On screen as bars
5. Use Android Studio System Trace for thread-level analysis

### "Initial load is slow"

The first 2-3 `getSnapshot` calls take 300-500ms because:
- `ensureOpen()` initializes the Rust runtime, opens DB
- First query loads track metadata from SQLite
- Buffer is cold — needs to fetch first pages

This is expected. Subsequent snapshots are 30-50ms.

## Architecture Decisions

### Why event-driven push instead of polling?

Previously polled every 700ms. Problems:
- Up to 700ms latency between action and UI update
- Wasted bridge calls when nothing changed
- No way to get immediate feedback after `setLibraryTrackVisibleRange`

Now: Rust observer thread watches all `tokio::sync::watch` channels and pushes events within 16ms of any state change.

### Why FlashList instead of VirtualizedList?

`VirtualizedList` creates/destroys React component instances as you scroll. During fast flings, it can't mount new cells fast enough → blank spacers appear. FlashList uses **native cell recycling** (like RecyclerView/UITableView) — it reuses already-rendered native views and swaps data into them. No mounting overhead during scroll.

### Why refs for callbacks in track rows?

If `onPlay`, `onDownload`, `onSelect`, or `pendingAction` were passed as props or via a memoized context value, every change would cause all visible rows to re-render (FlashList doesn't unmount them, but React still runs the component function). Using a stable ref-based context means the context value identity never changes, so `React.memo` correctly skips re-renders for unchanged rows.

### Why overscan ±200 items?

At 64px per row, 200 items = 12,800px of pre-requested data. On a typical phone (~800px viewport), this means you can scroll ~16 screens before needing new data. Combined with the 1024-row Rust buffer, you rarely hit a cache miss during normal use.

## HWUI Profiling Results (`adb shell dumpsys gfxinfo`)

### Debug Build

| Metric | Value |
|--------|-------|
| Total frames rendered | 2334 |
| Janky frames | 205 (8.78%) |
| 50th percentile | 7ms |
| 90th percentile | 15ms |
| 95th percentile | 23ms |
| 99th percentile | 57ms |
| High input latency | 1730 |
| Slow UI thread | 56 |
| Frame deadline missed | 61 |

**Diagnosis:** GPU/native rendering is fine (most frames < 12ms). The massive "High input latency: 1730" means the JS thread is busy during scrolling (JSON parse + React reconciliation blocks touch event processing). This causes the "unresponsive" feeling during fast flings.

### Release Build

| Metric | Value |
|--------|-------|
| Total frames rendered | 1742 |
| Janky frames | 39 (2.24%) |
| 50th percentile | 6ms |
| 90th percentile | 9ms |
| 95th percentile | 11ms |
| 99th percentile | 32ms |
| High input latency | 291 |
| Slow UI thread | 18 |
| Frame deadline missed | 20 |

**Diagnosis:** Excellent performance. Hermes optimized bytecode reduces JS execution time dramatically. Input latency drops from 1730 → 291 (6x improvement). Frame times are well under budget — 95th percentile at 11ms leaves 5ms headroom for a 60fps target. Per-frame breakdown shows most frames completing in 4-7ms total (Draw + Prepare + Process + Execute).

### Key Takeaway

**Always profile in release mode.** Debug Hermes is 5-10x slower than optimized. The "blank cells during fast scroll" issue observed in debug completely disappears in release because:
- JS thread processes events fast enough to keep up with fling velocity
- React reconciliation completes within the frame budget
- FlashList cell recycling has time to swap data before the cell becomes visible

To build release: `npx expo run:android --variant release` (note: ~18 min build time due to Rust cross-compilation).

---

## Files

| File | Role |
|------|------|
| `crates/tape-mobile-bridge/src/commands.rs` | `MobileBridge` — Rust bridge API, observer lifecycle |
| `crates/tape-mobile-bridge/src/android.rs` | JNI exports, snapshot callback |
| `crates/tape-app/src/controllers/refresh.rs` | `set_library_track_visible_range`, publish range logic |
| `crates/tape-app/src/controllers/state.rs` | Buffer/publish size constants |
| `modules/tape-mobile-bridge/android/.../TapeMobileBridgeModule.kt` | Expo module, events, JNI declarations |
| `modules/tape-mobile-bridge/src/index.ts` | JS bridge bindings |
| `src/tape/client.ts` | `TapeMobileClient` interface and implementation |
| `src/components/VirtualizedTrackList.tsx` | FlashList wrapper, range reporting, row components |
| `app/index.tsx` | Top-level state, snapshot subscription, range dedup |
