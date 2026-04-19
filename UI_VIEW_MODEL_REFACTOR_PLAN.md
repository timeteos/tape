# UI View Model Refactor Plan

## Goal

Stop using a single `AppViewModel` as the default transport between `tape-app` and `tape-ui`.

The app should publish smaller view models per surface:

- `PlayerViewModel`
- `LibraryViewModel`
- `TracklistViewModel`
- `SearchBarViewModel`
- `TagsViewModel`

A root `AppViewModel` may still exist as a composed snapshot, but it should not be the default update path.

## Problems In The Current Shape

- `AppViewModel` mixes unrelated surfaces and is rebuilt frequently.
- The library payload can contain both track rows and album rows at the same time.
- The UI receives more data than it needs for most updates.
- The current single `watch::Receiver<AppViewModel>` forces the UI boundary to be coarse-grained.

## Target Shape

### Root

```rust
pub struct AppViewModel {
    pub player: Option<PlayerViewModel>,
    pub library: LibraryViewModel,
    pub tracklist: TracklistViewModel,
    pub search: SearchBarViewModel,
    pub tags: TagsViewModel,
    pub last_error: Option<String>,
}
```

### Library

```rust
pub enum Group {
    Track { selected: bool },
    Album { selected: bool },
    Artist { selected: bool },
}

pub struct LibraryHeaderViewModel {
    pub groups: [Group; 3],
}

pub struct TrackData {
    pub total_count: usize,
    pub visible_range: std::ops::Range<usize>,
    pub rows: Vec<TrackRowViewModel>,
    pub sort_attribute: TrackSortAttribute,
    pub sort_ascending: bool,
}

pub struct AlbumData {
    pub total_count: usize,
    pub visible_range: std::ops::Range<usize>,
    pub rows: Vec<AlbumViewModel>,
    pub sort_attribute: AlbumSortAttribute,
    pub sort_ascending: bool,
}

pub struct AlbumDetailViewModel {
    pub album_index: usize,
    pub album: AlbumViewModel,
    pub tracks: Vec<TrackRowViewModel>,
}

pub struct ArtistData {
    pub total_count: usize,
    pub visible_range: std::ops::Range<usize>,
    pub rows: Vec<ArtistViewModel>,
}

pub enum LibraryData {
    Track(TrackData),
    Album(AlbumData),
    AlbumDetail(AlbumDetailViewModel),
    Artist(ArtistData),
}

pub struct LibraryViewModel {
    pub header: LibraryHeaderViewModel,
    pub selected_track_id: Option<TrackId>,
    pub data: LibraryData,
}
```

Notes:

- `AlbumDetail` is explicit instead of being inferred from `selected_album_index`.
- Search state moves out of `LibraryViewModel`.
- Library content becomes a proper enum so impossible states are not representable.

## Transport Strategy

Expose separate subscriptions from `AppShell`:

- `subscribe_player()`
- `subscribe_library()`
- `subscribe_tracklist()`
- `subscribe_search()`
- `subscribe_tags()`
- `subscribe_root()` for optional composed snapshots

This keeps the root snapshot available without making it the main transport.

## Implementation Steps

1. Introduce split surface view models in `tape-app`.
2. Replace the single app-wide watch sender/receiver pair with per-surface channels.
3. Publish surface updates independently while keeping an optional root snapshot.
4. Update `tape-ui::root` to store split view state instead of one `AppViewModel`.
5. Migrate library rendering to `LibraryData` enum matching.
6. Migrate player, tracklist, search, and tags rendering to their dedicated view models.
7. Remove old helper methods on `AppViewModel` that only exist to compensate for the flat shape.
8. Add tests for the new library shape and surface publishing behavior.

## First Slice

The first implementation slice should be:

- define the split view models
- add split subscriptions in `tape-app`
- switch `tape-ui` root to consume split channels
- move the library to `LibraryData`

That gets the architecture moving in the right direction without blocking later refinement such as virtualization and narrower row-range updates.
