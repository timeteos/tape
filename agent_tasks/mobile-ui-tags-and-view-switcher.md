# Mobile UI: Header Row, Tags Menu, View Switcher, Download Indicator, Play/Random Controls

## Goal

Implement the next mobile library screen iteration with these top-level areas, in this order:

1. top row:
   - left: `🏷️ Tags`
   - center/right area: current view selector, shown as `🗂️ Titles` for the titles view and the equivalent for albums
   - far right: a download-status icon `💾`
2. second row:
   - two centered buttons: `Play` and `Random`
3. main content:
   - the actual library data for the currently selected view

The requested mental model for the top row is:

`🏷️tags---------------🗂️titles---💾`

Keep the first version visually simple. Prioritize correct behavior and wiring over polish.

Important: **do not tackle the separate download-progress task right now**. The only download-related work in this task is the top-header icon that indicates whether the current view is fully downloaded.

---

## Exact Product Requirements

### 1. Top row layout

The connected library screen header should become a simple row with three interactive/status areas:

- left: `🏷️ Tags`
- middle/right: a view selector showing the current view, starting with `🗂️ Titles`
- far right: `💾` download-status indicator

Use a simple layout. The exact spacing can be flexible as long as the structure is clearly:

- tags control on the left
- view selector toward the right
- download indicator at the far right

Do not build a complex custom toolbar.

---

## 2. `🏷️ Tags` button and menu behavior

Add a `🏷️ Tags` button in the top-left corner of the connected library screen.

When tapped, it should open the simplest acceptable menu/sheet/popover for now. A basic overlay, modal sheet, or simple popover is fine.

The menu must list tags and support the **same interaction semantics as desktop `tape-ui`** for selection. This is the most important part of the task.

### Required desktop references

Read these carefully before changing mobile:

- `crates/tape-ui/src/components/panels.rs`
  - `render_filter_panel`
- `crates/tape-app/src/controller/refresh.rs`
  - `refresh_tags`
  - `library_track_filter`
- `crates/tape-app/src/controller/commands.rs`
  - `AppCommand::SetSelectedTags`
- `crates/tape-app/src/controller/publish.rs`
  - `build_tags_view_model`
- `crates/tape-app/src/view_models/tags.rs`
- `crates/tape-app/src/app_shell.rs`
  - `set_selected_tags`

### Desktop semantics to preserve exactly

There are two distinct interaction behaviors on desktop:

1. **row/text click semantics**
2. **dot click semantics**

The user explicitly asked for the same desktop selection behavior, so mobile must preserve it even if the visuals are simplified.

#### A. When no filter is active

- Clicking a tag row/text selects **only that tag**.
- On desktop, `has_active_filter == false` means tags are visually treated as selected, but there is no explicit filter yet.

#### B. When exactly one tag is selected

- Clicking the selected tag row/text resets the filter (`None`).
- Clicking another tag row/text selects only the clicked tag.

#### C. When multiple tags are selected

- Clicking a selected tag row/text removes it from the selection.
- Clicking an unselected tag row/text adds it to the selection.

#### D. Dot/toggle click behavior while a filter is active

Desktop also shows a colored dot only when a filter is active.
That dot has slightly different behavior:

- clicking the dot on a selected tag removes it from the current set;
- clicking the dot on an unselected tag adds it to the current set.

This dot/toggle behavior does **not** do the single-select reset logic from the row/text click.

#### E. Header actions on desktop

Desktop currently has:

- `Select all`
- `Reset`

If easy, include both in the mobile tag menu.
If scope must stay tight, `Reset` is more important than `Select all`, but the ideal result is to include both.

#### F. Filter semantics in `tape-app`

Backend semantics are:

- `None` => no tag filter
- `Some(empty set)` => `HasNoTags`
- `Some(one tag)` => `HasTag`
- `Some(many tags)` => `HasAnyTag`

Important: multi-tag filtering is currently **OR**, not AND.

Relevant code:

- `crates/tape-app/src/controller/refresh.rs`
  - `library_track_filter`

### Important DTO / bridge gap to fix

Current mobile tags DTOs do **not** expose enough state to reproduce desktop behavior.

Current state:

- `crates/tape-mobile-bridge/src/dto/tags.rs`
  - only exposes `id`, `name`, `last_used`, `track_count`
- `apps/mobile/src/tape/types.ts`
  - same reduced DTO shape
- `apps/mobile/src/tape/client.ts`
  - no method to set selected tags
- `apps/mobile/modules/tape-mobile-bridge/android/src/main/java/expo/modules/tapemobilebridge/TapeMobileBridgeModule.kt`
  - no `setSelectedTags` function yet

To implement mobile tag filtering correctly, add the missing plumbing.

Recommended changes:

1. In Rust mobile DTOs:
   - add `selected: bool` to `TagDto`
   - add `has_active_filter: bool` to `TagsDto`

2. In TypeScript mobile DTOs:
   - mirror those fields in `apps/mobile/src/tape/types.ts`

3. In bridge commands:
   - add a mobile bridge command to set selected tags
   - it should forward to `tape-app` / `AppShell::set_selected_tags`

4. In the React Native client:
   - add `setSelectedTags(...)` to `apps/mobile/src/tape/client.ts`
   - wire it through `apps/mobile/modules/tape-mobile-bridge/src/index.ts`
   - add the native Expo module function in Kotlin
   - add the JNI export in `crates/tape-mobile-bridge/src/android.rs`
   - add the Rust bridge-side command if missing in `crates/tape-mobile-bridge/src/commands.rs`

Use the existing patterns for:

- `setLibraryGroupBy`
- `setSearchQuery`
- `setLibraryTrackVisibleRange`

as the model for how to add the new command end-to-end.

---

## 3. View selector: `🗂️ Titles` / albums equivalent

Add a view selector in the top row, visually simple.

The current selected view should be shown in the header area, with these user-facing labels:

- `🗂️ Titles`
- `🗂️ Albums`

This is a UI mapping over the existing mobile library group API.

Recommended mapping:

- `Titles` => `groupBy = "track"`
- `Albums` => `groupBy = "album"`

Do not expose `artist` in this UI for now.

Relevant files:

- `apps/mobile/src/tape/client.ts`
  - already has `setLibraryGroupBy(groupBy)`
- `apps/mobile/src/tape/types.ts`
  - `LibraryGroupByDto = "track" | "album" | "artist"`
- `apps/mobile/app/index.tsx`
  - currently forces `track` view on load if connected and not already showing track data

You will probably need to change the current auto-forcing logic in `apps/mobile/app/index.tsx`.
Right now the screen effectively pushes the library into track mode:

- if connected and `trackData == null`, it calls `setLibraryGroupBy("track")`

That will fight the new selector if left unchanged.

Replace that behavior with something compatible with manual user selection.

### View-selector behavior

- The current view should reflect snapshot/library state, not only local UI state, if possible.
- When the user picks `Titles`, switch to `track` group.
- When the user picks `Albums`, switch to `album` group.
- Keep the initial implementation simple.
- It is acceptable if album detail navigation is not introduced yet; showing album rows for the album view is enough for this task unless it is already trivial.

### Relevant types already available

`apps/mobile/src/tape/types.ts` already includes:

- `TrackDataDto`
- `AlbumDataDto`
- `AlbumRowDto`
- `LibraryDataDto` with `kind: "track" | "album" | ...`

There is already a `VirtualizedTrackList` component:

- `apps/mobile/src/components/VirtualizedTrackList.tsx`

There is currently no album-list component in the mobile app. Build a simple one if needed.

Keep album UI minimal:

- album artwork if available
- album title
- artist name
- track count
- optional download status text if it is easy

Do not over-design it.

---

## 4. Download-status icon at the far right

The last item in the top row is a download icon.

Requested behavior:

- it must show `✅` **only if all tracks in the current view are downloaded**
- otherwise it should show a non-complete download indicator, for example `💾`

The user explicitly believes this should be computed from download state already stored in the DB and exposed when building the header view. Treat this as a **shared view-model / backend derivation problem**, not a React-only heuristic.

### Important scope note

Do **not** implement the separate download-progress task.
Do **not** add task progress UI.
Do **not** build notifications.

This task only needs a single boolean-like header status for the current view:

- fully downloaded or not fully downloaded

### Where to look in Rust

Current relevant code and types:

- `crates/tape-app/src/controller/util.rs`
  - `build_library_header(...)`
- `crates/tape-app/src/controller/publish.rs`
  - `build_library_view_model(...)`
- `crates/tape-app/src/view_models/library_header.rs`
  - currently only carries `groups`
- `crates/tape-app/src/controller/refresh.rs`
  - `track_availability(...)`
  - `refresh_album_rows(...)`
  - availability and album download aggregation logic
- `crates/tape-app/src/view_models/album.rs`
  - album rows already expose `download_status`

Current `LibraryHeaderViewModel` is too small for this feature:

- it currently only contains `groups: [Group; 3]`

So the next agent will likely need to extend shared Rust view models and DTOs.

### Recommended design direction

Add a single field to the shared library header model that expresses whether the current view is fully downloaded.

For example, something like:

- `all_downloaded: bool`

The exact name is up to the implementer, but keep it simple and shared.

Then propagate it through:

- `tape-app` view models
- mobile bridge DTOs if needed
- `apps/mobile/src/tape/types.ts`
- React Native header rendering

### Semantics for `all_downloaded`

Define it from the **current view**, not from the entire library.

Expected meaning:

- in `Titles` / track view:
  - `true` only if every track in the current filtered view is downloaded / locally available
- in `Albums` view:
  - `true` only if every track represented by the current filtered album view is downloaded / locally available

Use the same source-of-truth semantics as the backend availability model, not ad-hoc frontend inference.

### Important caution about virtualization

The mobile track list is windowed, but the header icon must reflect the **entire current view**, not only the currently visible window in React Native.

So this should **not** be derived from `trackData.rows` in the frontend.
It should come from the shared backend view-building path.

### Suggested backend approach

The user suggested this should be “one db request when building the view of this top header”.
That is directionally correct.

The implementation agent should inspect the cheapest correct place to compute it, probably during shared library/header derivation in `tape-app`, based on the current filter/group context and persisted blob/download state.

Good places to inspect:

- current library query state
- current filter derivation in `crates/tape-app/src/controller/refresh.rs`
- blob/download state via the catalog / blob cache status
- current header building path in `build_library_view_model` and `build_library_header`

The exact query is up to the implementer, but the result should be part of the shared view model, not reconstructed in React.

---

## 5. Centered `Play` and `Random` buttons below the top row

Below the top row, add two centered buttons:

- `Play`
- `Random`

The user specified layout and labels, not exact behavior. Implement the simplest sensible behavior that matches the current capabilities of the bridge. Do not invent unsupported backend APIs.

### Constraints

Inspect available mobile commands first:

- `apps/mobile/src/tape/client.ts`
- `apps/mobile/modules/tape-mobile-bridge/src/index.ts`
- `apps/mobile/modules/tape-mobile-bridge/android/src/main/java/expo/modules/tapemobilebridge/TapeMobileBridgeModule.kt`
- `crates/tape-mobile-bridge/src/android.rs`
- `crates/tape-mobile-bridge/src/commands.rs`

Currently available relevant commands include:

- `playTrack(trackId)`
- `togglePlayback()`
- `selectTrack(trackId)`
- no obvious dedicated `play current filtered list`
- no obvious dedicated `shuffle play`

So the implementation should be pragmatic.

### Recommended first version behavior

- `Play`:
  - if there is visible track data and at least one real row, play the first playable track in the current visible data set
  - if already in album view and no album-to-track action exists yet, either:
    - disable the button for now with clear rationale in the handoff notes, or
    - if easy, use an already available current/selected track source
- `Random`:
  - if there is visible track data and at least one real row, choose a random playable row and call `playTrack(track.id)`
  - do not add a new backend shuffle API unless clearly necessary

If the next agent finds a better already-supported app-shell command for these buttons, they can use it, but should not expand scope heavily.

---

## 6. Actual data below the controls

Below the buttons, show the actual library content corresponding to the selected view:

- `Titles` => current track list UI
- `Albums` => album list UI

Keep existing connection/onboarding/player behavior intact.

Relevant current screen:

- `apps/mobile/app/index.tsx`

Right now the connected state renders:

- a header
- track list only
- player bar

This should be reorganized to:

1. top header row (`🏷️ Tags`, `🗂️ Titles/Albums`, download status icon)
2. second row (`Play`, `Random`)
3. data content
4. player bar

---

## Where To Find Relevant Info

### Desktop tag-filter behavior

Read these first and preserve behavior:

- `crates/tape-ui/src/components/panels.rs`
  - desktop tag panel interactions, including row/text click, dot click, `Select all`, `Reset`
- `crates/tape-app/src/controller/refresh.rs`
  - tag filter semantics and tag selection state generation
- `crates/tape-app/src/controller/commands.rs`
  - `AppCommand::SetSelectedTags`
- `crates/tape-app/src/controller/publish.rs`
  - `has_active_filter`
- `crates/tape-app/src/view_models/tags.rs`
  - `selected` and `has_active_filter`
- `crates/tape-app/src/app_shell.rs`
  - public app-shell command

### Shared header / download-state derivation

Read these for the new top-header download indicator:

- `crates/tape-app/src/controller/util.rs`
  - `build_library_header`
- `crates/tape-app/src/controller/publish.rs`
  - `build_library_view_model`
- `crates/tape-app/src/view_models/library_header.rs`
- `crates/tape-app/src/controller/refresh.rs`
  - `track_availability`
  - album aggregation paths
- `crates/tape-app/src/view_models/album.rs`

### Mobile app current screen

- `apps/mobile/app/index.tsx`
  - current connected/disconnected screen layout
- `apps/mobile/src/components/VirtualizedTrackList.tsx`
  - existing track list component
- `apps/mobile/src/tape/types.ts`
  - current DTO types including `TrackDataDto`, `AlbumDataDto`, `TagsDto`, `LibraryHeaderDto`
- `apps/mobile/src/tape/client.ts`
  - React Native bridge client surface

### Mobile bridge plumbing

- `apps/mobile/modules/tape-mobile-bridge/src/index.ts`
  - JS wrapper over native module
- `apps/mobile/modules/tape-mobile-bridge/android/src/main/java/expo/modules/tapemobilebridge/TapeMobileBridgeModule.kt`
  - Expo native module functions
- `crates/tape-mobile-bridge/src/android.rs`
  - JNI exports
- `crates/tape-mobile-bridge/src/commands.rs`
  - Rust bridge commands forwarding to `AppShell`
- `crates/tape-mobile-bridge/src/dto/tags.rs`
  - tags DTO conversion
- `crates/tape-mobile-bridge/src/dto/library.rs`
  - library/header DTO conversion
- `crates/tape-mobile-bridge/src/dto/app.rs`
  - snapshot root DTO includes `library` and `tags`

---

## Suggested Implementation Plan

### Step 1: extend shared tags DTOs and add bridge command

Add enough mobile bridge support so React Native can render desktop-equivalent tag filter state and update it.

Expected files:

- `crates/tape-mobile-bridge/src/dto/tags.rs`
- `apps/mobile/src/tape/types.ts`
- `crates/tape-mobile-bridge/src/commands.rs`
- `crates/tape-mobile-bridge/src/android.rs`
- `apps/mobile/modules/tape-mobile-bridge/android/src/main/java/expo/modules/tapemobilebridge/TapeMobileBridgeModule.kt`
- `apps/mobile/modules/tape-mobile-bridge/src/index.ts`
- `apps/mobile/src/tape/client.ts`

### Step 2: extend shared header model with all-downloaded state

Add a shared header-level field for whether the current view is fully downloaded.

Likely files:

- `crates/tape-app/src/view_models/library_header.rs`
- `crates/tape-app/src/controller/util.rs`
- `crates/tape-app/src/controller/publish.rs`
- `crates/tape-mobile-bridge/src/dto/library.rs`
- `apps/mobile/src/tape/types.ts`

Compute it from backend state for the whole current view, not just visible React rows.

### Step 3: build simple top-row UI

In `apps/mobile/app/index.tsx` or extracted components:

- add the `🏷️ Tags` button
- add the view selector with `🗂️ Titles` / `🗂️ Albums`
- add the far-right download icon that becomes `✅` only when the shared header says the current view is fully downloaded

### Step 4: build the tag menu UI

- add a simple menu/modal showing tags
- implement row/text click semantics matching desktop
- if feasible, also render a small separate toggle control per row to mimic desktop dot behavior
- include `Reset`, ideally also `Select all`

### Step 5: add `Play` and `Random`

- place them centered below the top row
- implement the simplest sensible supported behavior using existing commands

### Step 6: add album list rendering

- keep `VirtualizedTrackList` for titles
- add a minimal album list component or inline rendering for albums
- ensure the main content switches based on `snapshot.library.data.kind`

---

## Implementation Notes / Cautions

### Preserve existing mobile behavior where possible

Do not break:

- onboarding / disconnected flow
- snapshot refresh behavior
- visible range requests for track virtualization
- existing per-track play/download/select actions
- player bar

### Do not keep tag selection as a mobile-only local source of truth

The source of truth should remain in `tape-app` via `set_selected_tags` and snapshot state.

Use local UI state only for menu visibility and small presentation details.

### Be careful with current `has_active_filter` semantics

In `tape-app`, `has_active_filter` is implemented as `selected_tags.is_some()`.
That means the `HasNoTags` case counts as an active filter.
Do not “fix” that on mobile unless intentionally changing shared semantics.

### Important note about the download icon

The far-right icon is **not** a progress widget.
It is only a compact completeness indicator for the current view.

Do not pull in the other task about:

- connection status surfaces
- live replication progress
- task progress bars
- notifications
- download task lifecycle UI

That is out of scope for this task.

### Album view scope

Keep album view simple.
This task is about surfacing the selector and rendering album rows, not full album-detail navigation unless it is already trivial.

### Labels / icons

Use these user-facing labels in the first version:

- `🏷️ Tags`
- `🗂️ Titles`
- `🗂️ Albums`
- `Play`
- `Random`
- `✅` only when all tracks in the current view are downloaded
- otherwise a non-complete download indicator such as `💾`

---

## Acceptance Criteria

- Connected mobile library screen has a top-left `🏷️ Tags` button.
- Tapping it opens a simple tag menu/list.
- Mobile tag selection behavior matches desktop semantics for row/text clicks and toggle/dot clicks.
- Tag filter state is driven by shared snapshot state from `tape-app`.
- The top-row view selector lets the user switch between `🗂️ Titles` and `🗂️ Albums`.
- The screen no longer forcibly resets the library to track mode in a way that breaks the selector.
- The far-right download icon shows `✅` only when all tracks in the current view are downloaded.
- That download completeness state is derived from shared backend/view-model logic, not only from currently visible React rows.
- Below the top row, there are two centered buttons: `Play` and `Random`.
- Below those buttons, the screen shows actual data for the selected view.
- `Titles` view renders track data.
- `Albums` view renders album data.
- Existing player bar remains functional.
- Existing disconnected/onboarding flow remains functional.

---

## Suggested Verification

### Rust / bridge

If shared Rust or bridge code changes:

- `cargo check -p tape-mobile-bridge`
- `cargo test -p tape-app` if shared view-model/header wiring changes

### Mobile TypeScript

From `apps/mobile`:

- `bunx tsc --noEmit`
- `bun run lint`

### Manual verification

1. Open the mobile app connected to a library.
2. Confirm the top row shows `🏷️ Tags` on the left, the view selector in the header area, and the download indicator on the far right.
3. Tap `🏷️ Tags` and verify tags appear.
4. Verify desktop-equivalent tag selection behavior:
   - no active filter -> tapping a tag selects only it
   - one selected -> tapping it resets
   - one selected -> tapping another replaces it
   - multiple selected -> tapping selected removes it
   - multiple selected -> tapping unselected adds it
   - if a separate toggle/dot control is rendered, verify its add/remove-only semantics
5. Verify the track list updates after tag changes.
6. Verify the download icon shows `✅` only when the whole current view is fully downloaded.
7. Switch to `🗂️ Albums` and confirm album rows render.
8. Switch back to `🗂️ Titles` and confirm track rows render.
9. Tap `Play` and `Random` and verify they do something sensible without crashing.
10. Confirm disconnected/onboarding flow still works.

---

## Do Not

- Do not tackle the separate mobile download-progress / connection-status task.
- Do not build task progress UI.
- Do not invent a separate mobile-only tag filtering model.
- Do not re-implement different tag semantics from desktop.
- Do not leave the old forced-track-mode effect in place if it breaks the selector.
- Do not derive the all-downloaded icon only from currently visible React rows.
- Do not over-design the tag menu.
- Do not expand scope into artist view.
- Do not add unsupported backend playback APIs unless clearly necessary.
