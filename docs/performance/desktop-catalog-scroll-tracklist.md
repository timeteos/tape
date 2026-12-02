# Desktop catalog, scrolling and tracklist profiling — 2026-12-02

## Result

Three desktop operations were profiled and optimized across two low-end/mid-range Linux laptops on copies of a 6,546-track synced library (663 albums, 449 artists, 13 tags; `timothee` tag: 1,656 tracks):

- **Opening catalog views:** `47%` faster on Home (`111.8 → 58.9 ms` on OldBatLaptop; `113 → 41 ms` on blanche-neige), `36–52%` faster on Albums, `37–57%` faster on Artists, and `16–59%` faster to first rows on Tracks and sorts (with parallel rail + row loading, indexed default sort, materialized file sums, batched Home, and async coalesced settings persistence).
- **Scrolling:** dropped frames (`> 16.7 ms`) fell to **0 across all 21 catalog scroll runs** on OldBatLaptop (`16 → 0` on Tracks wheel 30/s, `15.5 → 0` on Albums wheel, `10.5 → 0` on Albums rail drag) and from **441/2,013 to 1/2,641** across catalog scrolling on blanche-neige (`139/253 → 0/253` Tracks wheel, `107/257 → 0/257` Albums wheel, `149/247 → 1/283` Albums rail drag). Per-frame CPU cycles dropped by `3.3–4.3×` on Tracks and Albums (`17.7 → 4.1 M` cycles on Tracks wheel 30/s).
- **Tracklist & Play All:** Tracklist close dropped from `18.3 → 7.8 ms` (`4.5 → 0` over budget) and open from `27.0 → 16.5 ms` (`23.6 → 13.6 M` cycles) on OldBatLaptop; on blanche-neige open dropped `12.0 → 6.9 ms`, close `7.9 → 4.2 ms`, and tracklist wheel dropped frames `111/269 → 4/275`. Play All (6,546 tracks) dropped from `626 → 130 ms` on OldBatLaptop (source flush `442 → 26 ms`) and `61 → 22 ms` (confirm to start) on blanche-neige.

All measurements compare baseline `develop` (`9b8ba3b1`) against candidate `d8847689` on the same library upgraded to catalog schema v28 / tracklist schema v3. Follow-up cleanups applied on top of `d8847689` (`reported_on` skipping local tracks, skipping empty download `LEFT JOIN`s in `materialized_files_by`, 4 px vertical rail hit padding, and `rounded_sm` consistency) are noted below.

## Setup

- **`OldBatLaptop`:** Intel Core i7-10510U (4C/8T, 0.4–4.9 GHz), Intel UHD (Comet Lake GT2) on Mesa 26.0.8 / Vulkan, 15 GiB RAM, GNOME 50.1 on Wayland at 1920×1080 @ 60 Hz, scale 1.0, AC power, `balanced` power profile (`powersave` / `balance_performance`). Two counter-only sessions (`clean-1`, `clean-2`) plus one `perf record --user-callchains` session (`record-1`), release build with frame pointers and line tables.
- **`blanche-neige`:** Intel Core i5-5350U (2C/4T), Intel HD Graphics 6000 on Mesa 26.2.5, 7.6 GiB RAM, Hyprland on native Wayland at 1440×900 @ 60 Hz, scale 1.0, `schedutil`. 21 scenarios, 125 trials, plus `perf record`.

## Root causes identified by `perf`

1. **Low-clocked laptop cores amplify per-frame cycle cost:** on `OldBatLaptop` (`balanced`), slow 30/s wheel scrolling clocks the CPU to `1.6–1.75 GHz` and a Tracklist toggle from idle lands at `0.83 GHz`. Under `performance` (`4.8 GHz`) zero baseline frames dropped; cutting CPU cycles per frame was therefore required for smooth balanced-mode laptops.
2. **Monolithic GPUI invalidation:** `TapeRoot` had no cached boundaries — every scroll tick, hover transition, 500 ms playback progress tick, and tracklist scroll rebuilt and re-laid out the sidebar, player bar, catalog, 64-div rail, and tracklist (`12.5%` whole-window Taffy relayout on OldBatLaptop; `111/269` Tracklist wheel drops on blanche-neige).
3. **Heavy Track rows and Album cards:** Tracks built ~20 nested flex divs, 6 hitboxes (3 `RevealText` hitboxes + 3 `MouseMoveEvent` listeners, `file_status` tooltip, `#` button, row), and width-dependent truncated text that missed GPUI's `LineLayout` cache whenever opening the 320 px tracklist panel shrunk column widths (`30.5%` Taffy on blanche-neige; `43%` Taffy + `19%` `cosmic-text` on OldBatLaptop Tracklist open). Albums cards built deep `picture_card`/`card_caption` trees (`36.9%` Taffy flex + `25.6%` block on blanche-neige rail scrub) and triggered unthrottled `zune_jpeg` decodes (`6.7%` self CPU) on transient mid-drag frames.
4. **Serial catalog queries, unindexed default sort, and blocking settings writes:** `DeviceSettings` fsyncs blocked `catalog::show` and sorts (`10–17 ms`); queries ran serially and waited on the `41–46 ms` rail; default track sort joined the unindexed `albums` materialized view; `album_files`/`artist_files` scanned `tracks` with two `LEFT JOIN`s; Home ran ~64 serial per-item queries; `tags()` computed and discarded a correlated `COUNT(*)` over a `SELECT DISTINCT` view.
5. **Tracklist Play All disk syncs:** `SourceBuilder::flush` committed 52 separate fsync'd Toasty transactions of 128 rows each while updating a JSON `records.value` index (`442 ms`), then `create_unless` ran 6,546 single-row `INSERT … SELECT`s (`~136 ms`).

## Changes

- **Tracklist & player (`tape-tracklist` schema v3, `tape-player`):** `PRAGMA synchronous = NORMAL` for on-disk tracklist DBs; dropped `records.value` index and replaced `find(value)` with indexed `find_record(id)` (all occurrences carry their record id); 4,096-row transactional multi-row `INSERT`s in `SourceBuilder`; single-statement `INSERT … SELECT` for canonical `create_unless` and single-scan + chunked inserts for shuffle; `upcoming()` range reads; `block_in_place` around long writes.
- **Catalog, storage & app (`tape-catalog` schema v28, `tape-storage`, `tape-app`):** `tracks.album_year` + exact `idx_tracks_default_sort` (verified zero sort in Turso `EXPLAIN QUERY PLAN`); ordered `idx_tracks_album` + partial `idx_tracks_album_cover`; file sums in `albums` + `artist_files` materialized view; indexed tag filters; dropped unused `tag_usage` count and hot-path `SUM(listens)`; deduplicated native SQL bulk lookups in `tape-storage`; async coalesced `DeviceSettings` writes for navigation preferences; parallel SQL on pooled readers (`tokio::try_join!` for window + rail); overlapping `SetRange` window splicing; parallel startup/tags refresh; batched parallel Home; `files_changed` split from `data_changed`; artwork miss caching.
- **Desktop GPUI (`apps/desktop`):** 4 `Entity::cached` surfaces (`Sidebar`, `PlayerBar`, `Catalog`, `Tracklist`); live-bounds canvas-painted 64-tick rail; flat `TrackRowElement` and `GridAlbumCard` using GPUI's width-independent `LineLayout` cache, single row hitbox, lazy tooltips, and zero-hitbox deferred hover reveal; slimmed Tracklist rows borrowing data and mounting action buttons only on the hovered row.

## Measurements (`9b8ba3b1` → `d8847689`)

### `OldBatLaptop` (1920×1080, balanced)

#### Opening views (median ms, click to painted)

| Action | Before (rows + rail) | After (rows) | After (rail) | Rows Δ | M cycles/click |
|---|---:|---:|---:|---:|---:|
| Startup → Home painted | 170.5 | 137.9 | – | −19% | – |
| Home | 111.8 | 58.9 | – | −47% | 278 → 111 |
| Tracks (6,546) | 101.7 | 85.1 | 92.8 | −16% | 282 → 296 |
| Albums (663) | 90.4 | 58.0 | 58.0 | −36% | 214 → 123 |
| Artists (449) | 66.2 | 41.7 | 44.1 | −37% | 117 → 50 |
| Tag `timothee` (1,656) | 87.0 | 78.6 | 78.6 | −10% | 188 → 196 |
| Sort by title | 112.3 | 89.2 | 94.7 | −21% | 311 → 264 |
| Sort by album | 86.5 | 72.5 | 84.7 | −16% | 276 → 257 |

#### Scrolling (p50 / p90 / p99 / max in ms; `>16.7 ms` per run; in-frame M cycles)

| Run | Before | After | >16.7 ms | M cycles |
|---|---|---|---|---|
| Tracks wheel 30/s ↓ | 9.8 / 14.1 / 19.3 / 19.9 | 4.5 / 5.0 / 5.8 / 6.9 | 16 → 0 | 17.7 → 4.1 |
| Tracks wheel 60/s ↓ | 7.5 / 10.2 / 15.4 / 20.3 | 3.9 / 4.9 / 5.6 / 6.8 | 2 → 0 | 18.7 → 4.2 |
| Tracks fling ↓ | 6.8 / 8.5 / 15.0 / 27.0 | 3.2 / 4.6 / 7.5 / 13.4 | 4 → 0 | 19.7 → 5.3 |
| Tracks rail drag | 6.4 / 8.6 / 20.3 / 23.8 | 3.0 / 7.2 / 11.2 / 13.1 | 12 → 0 | 20.3 → 5.9 |
| Albums wheel 30/s ↓ | 9.0 / 13.4 / 19.6 / 26.1 | 5.9 / 9.2 / 11.3 / 12.1 | 15.5 → 0 | 19.7 → 6.0 |
| Albums fling ↓ | 6.0 / 8.4 / 9.9 / 18.8 | 3.7 / 6.2 / 8.1 / 8.9 | 0.5 → 0 | 17.5 → 5.0 |
| Albums rail drag | 6.3 / 8.0 / 16.8 / 22.9 | 4.5 / 6.8 / 9.2 / 10.4 | 10.5 → 0 | 19.5 → 5.8 |
| Artists wheel 30/s ↓ | 8.7 / 9.1 / 10.8 / 12.3 | 4.2 / 4.9 / 5.6 / 6.2 | 0 → 0 | 7.6 → 3.8 |
| Tracklist wheel 30/s ↓ | 11.1 / 13.8 / 23.2 / 26.6 | 7.3 / 8.6 / 14.4 / 14.7 | 7.5 → 0 | 23.0 → 6.9 |
| Tracklist fling ↓ | 8.0 / 9.6 / 15.1 / 29.2 | 4.4 / 8.1 / 12.9 / 15.8 | 1.5 → 0.5 | 26.0 → 8.8 |

#### Tracklist toggle & Play All

| Metric | Before | After |
|---|---:|---:|
| Open tracklist, median / max (ms) | 27.0 / 29.3 | 16.5 / 22.7 |
| Open tracklist, M cycles | 23.6 | 13.6 |
| Close tracklist, median / max (ms) | 18.3 / 19.4 | 7.8 / 9.7 |
| Close tracklist, >16.7 ms (of 7) | 4.5 | 0 |
| Play All (6,546 tracks), confirm → painted (ms) | 626 | 130 |
| Play All, source flush total (ms) | 442 (52 batches) | 26 (2 batches) |

### `blanche-neige` (1440×900, 2C/4T)

#### Opening views & Tracklist (p50 / p90 / p99 / max in ms, time to paint)

| Scenario | Before | After (rows) | After (rail p50/p90) |
|---|---|---|---|
| Startup | 583 / 682 / 733 / 739 | 381 / 495 / 564 / 572 | – |
| Open Tracks | 133 / 142 / 146 / 146 | 55 / 69 / 72 / 72 | 59 / 69 |
| Open Albums | 86 / 100 / 103 / 103 | 41 / 51 / 60 / 61 | 58 / 67 |
| Open Artists | 46 / 55 / 60 / 60 | 20 / 24 / 28 / 28 | 28 / 44 |
| Open first tag | 79 / 86 / 87 / 87 | 66 / 76 / 84 / 85 | 66 / 76 |
| Return Home | 113 / 117 / 120 / 120 | 41 / 48 / 49 / 49 | – |
| Sort by Title | 135 / 144 / 146 / 147 | 68 / 75 / 76 / 76 | 80 / 87 |
| Open Tracklist | 12.0 / 13.7 / 14.0 / 14.0 | 6.9 / 7.7 / 7.8 / 7.8 | – |
| Close Tracklist | 7.9 / 8.6 / 8.7 / 8.7 | 4.2 / 5.6 / 5.7 / 5.8 | – |
| Play All request | 25 / 35 / 37 / 37 | 18 / 23 / 29 / 29 | – |
| Play All confirm | 61 / 91 / 123 / 127 | 22 / 44 / 73 / 77 | – |

#### Scrolling (p50 / p90 / p99 / max in ms; frames `> 16.7 ms`)

| Scenario | Before | After | >16.7 ms |
|---|---|---|---|
| Tracks wheel | 17.2 / 19.4 / 21.4 / 23.9 | 7.0 / 7.6 / 8.5 / 8.8 | 139/253 → 0/253 |
| Tracks fling | 10.9 / 13.2 / 17.9 / 18.8 | 7.7 / 9.1 / 10.5 / 10.8 | 3/165 → 0/188 |
| Tracks rail | 12.0 / 19.1 / 25.1 / 26.8 | 5.9 / 8.5 / 11.8 / 15.3 | 35/253 → 0/465 |
| Albums wheel | 15.8 / 19.3 / 21.3 / 22.4 | 7.5 / 9.5 / 12.4 / 15.5 | 107/257 → 0/257 |
| Albums fling | 12.0 / 15.4 / 18.6 / 19.8 | 7.9 / 9.9 / 13.5 / 15.2 | 6/140 → 0/176 |
| Albums rail | 18.1 / 20.6 / 24.8 / 45.5 | 9.7 / 11.0 / 13.8 / 19.7 | 149/247 → 1/283 |
| Artists wheel | 12.0 / 12.4 / 14.0 / 15.5 | 6.4 / 6.7 / 7.0 / 7.3 | 0/240 → 0/240 |
| Artists fling | 8.9 / 10.0 / 14.0 / 15.3 | 7.5 / 8.4 / 9.7 / 10.9 | 0/184 → 0/188 |
| Artists rail | 13.1 / 14.7 / 16.0 / 18.4 | 7.8 / 8.9 / 9.5 / 10.4 | 2/274 → 0/391 |
| Tracklist wheel | 15.2 / 19.6 / 24.9 / 29.2 | 9.7 / 10.7 / 17.8 / 20.5 | 111/269 → 4/275 |

## Remaining hotspots & follow-ups

- **Applied after `d8847689`:**
  - `track_rows` now queries `reported_on` only for non-local tracks instead of all 1,024 rows (`12–23%` of Tracks/Sort/Tag open CPU in `d8847689`).
  - `Catalog::materialized_files_by` skips both `downloading`/`pending_downloads` `LEFT JOIN` subqueries when both tables are empty.
  - Added 4 px vertical hit padding and hitbox occlusion/revalidation on the rail.
  - Aligned placeholder and selected album-card corners to `rems(0.25)` (`rounded_sm`).
  - Removed `WarmCovers` so album covers load continuously during rail scrubbing.
  - Simplified two-phase rail publishing to a single `tokio::try_join!` (parallel window + rail, one publish per view).
- **Left for future work:**
  - **Tracklist rows:** opening the tracklist panel on an idle core (`0.83 GHz` on OldBatLaptop) still spends `52%` in Taffy layout and `33%` in `shape_text`; flattening tracklist rows like `TrackRowElement` would push the open frame well below `10 ms`.
  - **Debug frame overlay:** GPUI's `DebugFrameOverlay::paint` (`frame-overlay` default feature) now accounts for `~17%` of all remaining scroll samples (`~15%` in `BoundsTree::insert`); disabling it in production release builds saves that outright.
  - **Title sort secondary keys:** desktop's `[Title, Artist, Album, TrackNumber]` sort still uses a Turso sorter because `idx_tracks_title` covers `(title, id)` only.
