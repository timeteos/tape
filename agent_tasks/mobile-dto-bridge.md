# Mobile DTO Bridge

## Goal

Add a mobile-facing DTO layer for the React Native app.

The DTO layer should let `apps/mobile` consume `tape-app` view models through simple JSON-like shapes without forcing `tape-app` internals to become FFI-friendly.

## Important Context

`tape-app` is the shared application boundary. It owns app state, commands, and view models.

Mobile should not call into controller internals. Mobile should talk to a bridge API that:

- opens/owns an `AppShell`;
- reads current app view snapshots;
- sends app intent commands;
- exposes simple DTOs to TypeScript.

DTO means "Data Transfer Object": a plain bridge shape used only to move data between Rust and React Native.

## Do Not

- Do not move product/application state into DTOs.
- Do not make `tape-app` view models awkward just to satisfy FFI.
- Do not mirror every file in `crates/tape-app/src/view_models/`.
- Do not put React Native navigation, modal, scroll, or gesture state into DTOs.
- Do not hide catalog/database access behind a generic mobile storage DTO or service.
- Do not add a broad catch-all bridge command like `execute(command: string)`.

## Recommended Layout

Create a Rust bridge crate:

```text
crates/tape-mobile-bridge/
  Cargo.toml
  src/lib.rs
  src/dto/mod.rs
  src/dto/app.rs
  src/dto/library.rs
  src/dto/player.rs
  src/dto/replication.rs
  src/dto/tags.rs
  src/commands.rs
```

Create TypeScript types/client files in the mobile app:

```text
apps/mobile/src/tape/types.ts
apps/mobile/src/tape/client.ts
```

It is fine to keep all TypeScript DTO types in one `types.ts` file at first. Split later only if it becomes hard to read.

## DTO Grouping

Group DTOs by mobile/API surface:

- `app`: top-level composed app snapshot.
- `library`: library header, track data, album data, artist data, detail states.
- `player`: playback state and current track display.
- `replication`: peers, discovery, pairing, sync/download task state.
- `tags`: tag rows and tag selection/filter display.

Do not create one DTO file per existing view-model file.

## Rust DTO Rules

DTOs should use bridge-friendly types:

- `String` for IDs and labels.
- `u32` or `u64` for counts/ranges/progress where appropriate.
- explicit `visible_start` / `visible_end` instead of `Range<usize>`.
- `Option<T>` for nullable data.
- `Vec<T>` for arrays.
- simple enums with clear variants.

Examples:

```rust
pub struct TrackDataDto {
    pub total_count: u32,
    pub visible_start: u32,
    pub visible_end: u32,
    pub rows: Vec<TrackRowDto>,
}

pub struct TrackRowDto {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub is_selected: bool,
    pub is_current: bool,
    pub availability: TrackAvailabilityDto,
}
```

Conversions should live in the bridge crate, not in `tape-app`:

```rust
impl From<tape_app::TrackData> for TrackDataDto {
    fn from(value: tape_app::TrackData) -> Self {
        // mechanical conversion only
    }
}
```

If conversion can fail because of integer size, return a bridge error instead of panicking.

## TypeScript DTO Rules

The TypeScript DTOs should match the exported bridge shape, using camelCase:

```ts
export type TrackDataDto = {
  totalCount: number;
  visibleStart: number;
  visibleEnd: number;
  rows: TrackRowDto[];
};
```

Keep these as transport types. React components may derive local UI state from them, but should not mutate them as app state.

## Bridge Command Rules

Expose intent commands, not UI gestures:

Good:

```text
setSearchQuery(query)
setLibraryGroupBy(groupBy)
setLibraryTrackVisibleRange(start, end)
selectTrack(trackId)
playTrack(trackId)
togglePlayback()
seekPlayback(positionMs)
downloadTrackFromMainNode(trackId)
startLibraryDiscovery()
submitPairingCode(code)
```

Avoid:

```text
clickedTrackRow(index)
openedModal(name)
tappedReactNativeCell(index)
scrolledPixels(y)
```

Use stable IDs for action targets. Do not expose durable index-based commands.

## Initial Acceptance Criteria

- A `tape-mobile-bridge` crate exists and depends on `tape-app`.
- Rust DTOs exist for at least app, library, player, replication, and tags surfaces.
- DTO conversions are mechanical and live in the bridge crate.
- TypeScript DTO types exist under `apps/mobile/src/tape/types.ts`.
- A small mobile client placeholder exists under `apps/mobile/src/tape/client.ts`.
- Public bridge commands use intent names and stable IDs.
- `cargo check --workspace` passes.

## Suggested First Slice

Implement only snapshot conversion first:

1. Add the bridge crate to the workspace.
2. Define `AppDto`.
3. Convert `tape_app::AppViewModel` into `AppDto`.
4. Add matching TypeScript types.
5. Leave native module/export mechanics as placeholders if needed.

After that, add command functions.
