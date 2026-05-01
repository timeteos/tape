# Library Track Windowing

## Context

Tape currently exposes `TrackData` from `tape-app` to the UI:

```rust
pub struct TrackData {
    pub total_count: usize,
    pub visible_range: Range<usize>,
    pub rows: Vec<TrackRowViewModel>,
    pub sort_attribute: TrackSortAttribute,
    pub sort_ascending: bool,
}
```

This shape is compatible with both GPUI and React Native virtualized lists, but the current producer still builds and publishes the whole track list. For a library with 100k tracks, opening the app should not allocate and clone 100k `TrackRowViewModel`s just to render the first screen.

There are two distinct windowing strategies and they should not be conflated:

1. `tape-app` / catalog data windowing, to avoid frequent database calls.
2. UI rendering virtualization, to avoid rendering too many rows.

The UI should keep owning rendering virtualization. `tape-app` should own the larger data buffer used to amortize catalog/database access.

## Goal

Implement app-side track row windowing for the library track view.

`tape-app` should maintain an internal buffered window of track rows, for example 1024 rows around the requested viewport. It should publish only a smaller view-model window to the UI, for example 128 rows, while keeping enough adjacent rows cached internally to avoid issuing a database query for every small scroll movement.

The exact constants can be tuned, but the intended model is:

- catalog/database fetch window: about `1024` rows;
- UI view-model publish window: about `128` rows;
- UI render window: owned by GPUI / React Native and not hard-coded into catalog queries.

## Desired Model

When the UI reports that it needs rows around a visible range:

```text
visible rows requested by UI: 1200..1240
```

`tape-app` should expand that request into a larger internal buffer:

```text
app buffer loaded from catalog: 768..1792
```

Then publish only the smaller useful view-model window:

```text
TrackData {
  total_count: 100000,
  visible_range: 1152..1280,
  rows: 128 row view models,
  ...
}
```

If the UI later requests `1230..1270`, `tape-app` should satisfy that from the existing internal buffer without a new catalog query.

If the UI requests a range near or outside the internal buffer edge, `tape-app` should load a new larger buffer from the catalog.

## Requirements

- Keep `TrackData` as the UI-facing shape unless there is a strong reason to rename fields.
- Treat `TrackData.visible_range` as the range covered by `TrackData.rows`, not necessarily the exact pixel-visible UI range.
- Add an app-level command or request path for updating the requested library track range.
- Keep UI-specific virtualization state out of shared view models.
- Push filtering, sorting, `LIMIT`, and `OFFSET` down to `tape-catalog` instead of loading all tracks and sorting in memory.
- Add a catalog count query for the active track filter so `total_count` does not require loading all matching tracks.
- Avoid rebuilding `TrackRowViewModel`s for rows outside the app buffer.
- Avoid cloning the full library rows vector during publish.
- Apply `is_selected` and `is_current` only to the published row window, or expose selected/current IDs separately if that becomes cleaner.
- Preserve existing behavior for search, sort changes, selection, playback current row, and tracklist derivation.

## Implementation Notes

The current hot path to replace is:

- `AppController::refresh_library_rows`
- `AppController::build_library_view_model`
- `AppController::build_library_track_rows`

Today `refresh_library_rows`:

- calls `catalog.list_tracks()`;
- calls `query_library_tracks()`;
- sorts the full result in memory;
- builds one `TrackRowViewModel` per matching track;
- stores all rows in `state.library_rows`;
- later publish clones the whole vector to mark selected/current rows.

This should become a windowed projection, for example:

```rust
struct TrackRowBuffer {
    total_count: usize,
    loaded_range: Range<usize>,
    rows: Vec<TrackRowViewModel>,
}
```

`ProjectionState` can then keep:

```rust
library_track_buffer: TrackRowBuffer,
requested_track_range: Range<usize>,
```

Names are flexible. The important distinction is:

- loaded range: larger app/cache buffer;
- published range: smaller `TrackData.visible_range`;
- rendered range: UI toolkit concern.

## Catalog Work

`tape-catalog` already supports `TrackQuery.limit(...)` and `TrackQuery.offset(...)`. The missing pieces are:

- use those fields from `tape-app` for the library track view;
- map `TrackSortAttribute` to catalog `TrackSort` instead of sorting in `tape-app`;
- add a count API for the active `TrackFilter`, for example:

```rust
pub async fn count_tracks(&self, filter: TrackFilter) -> Result<usize, CatalogError>
```

The count query should match the same filter used by the window query.

## UI Contract

The UI should be able to notify `tape-app` when the list needs a new data range. The exact API can follow existing command patterns, but conceptually:

```rust
AppCommand::SetLibraryTrackVisibleRange { start: usize, end: usize }
```

The UI should not need to know the app buffer size. It only reports the range it wants or the range it is near.

For React Native, this maps naturally to `VirtualizedList` / `FlatList` callbacks. For GPUI, keep the existing smooth scrolling behavior but drive the requested range from the list viewport.

## Acceptance Criteria

- Opening a library with a large number of tracks does not build a `Vec<TrackRowViewModel>` for the full library.
- Publishing `LibraryData::Track` sends a bounded number of rows, not the full library.
- Small scroll movements inside the app buffer do not hit the database.
- Large jumps or scrolling near the buffer edge refresh the app buffer with a bounded catalog query.
- `total_count` remains accurate for the active search/filter.
- Sorting and search invalidate the current buffer and reload the correct first/requested window.
- Selection and current playback indicators remain correct within the published window.
- Existing tests are updated, and new tests cover buffer hits, buffer misses, search/sort invalidation, and published range bounds.

