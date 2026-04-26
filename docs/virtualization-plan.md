# Virtualizing Scrollable Views

## Problem

Scrolling through the track list causes CPU spikes and sluggish UI. Profiling shows that `render_track_rows` rebuilds all 355 rows (3–8ms) on every scroll frame — before GPUI even starts layout and paint. At 60Hz scrolling, this eats most of the 16ms frame budget.

The root cause: GPUI re-renders the full element tree on every scroll frame. Without virtualization, every row is constructed, laid out, and painted even when off-screen.

## Profiling results (355 tracks, release mode)

```
[perf] render_track_rows: 355 rows in 4.14ms
[perf] render_track_list total: 4.18ms
[perf] TapeRoot::render total: 4.26ms
```

The row construction alone is 95%+ of the render time. Layout and paint are on top of this.

## Current state of each scrolling view

| View | File | Virtualized? | Scroll handle | Scrollbar | Typical item count |
|------|------|--------------|--------------|-----------|--------------------|
| Track list | `track_list.rs` | ❌ | `ScrollHandle` on `TapeRoot` | ✅ custom scrollbar | 100s–1000s |
| Album grid | `album_grid.rs` | ✅ `UniformGrid` | None | ❌ | 10s–100s |
| Artist list | `artist_list.rs` | ❌ | None | ❌ | 10s–100s |
| Album detail | `album_detail.rs` | ❌ | None | ❌ | 5–20 per album |
| Artist detail | `artist_detail.rs` | ❌ | None | ❌ | 10–50 per artist |
| Tracklist panel | `panels.rs` | ❌ | None | ❌ | 10–50 |

**Priority order:** Track list ≫ Artist list > Album detail ≈ Artist detail ≈ Tracklist panel.

Album detail, artist detail, and the tracklist panel have bounded, small item counts — they can be deferred or skipped entirely.

## Existing infrastructure: `UniformGrid`

`uniform_grid.rs` already implements virtualized rendering for the album grid. It:

- Computes visible rows from scroll offset and viewport height
- Only renders visible rows ± `overscan_rows` (default 1)
- Handles its own `overflow_y: Scroll` internally
- Accepts an `Option<UniformListScrollHandle>` for external scroll control
- Uses a `render_item: Fn(usize, &mut Window, &mut App) -> AnyElement` callback

The key constraint: **items must be uniform height**. This is true for track rows and artist rows.

### API

```rust
uniform_grid(
    id: impl Into<ElementId>,
    item_count: usize,
    scroll_handle: impl Into<Option<UniformListScrollHandle>>,
    render_item: impl Fn(usize, &mut Window, &mut App) -> AnyElement + 'static,
) -> UniformGrid
```

Chainable: `.min_item_width(px)`, `.item_extra_height(px)`, `.gap(px)`, `.py(px)`

## Implementation plan

### Step 1: Create `UniformList` (new element, derived from `UniformGrid`)

`UniformGrid` is designed for multi-column grids. While you *can* force single-column by setting `min_item_width` very large, it's cleaner to extract a dedicated `UniformList` for single-column virtualized lists.

**Create `tape/crates/tape-ui/src/components/uniform_list.rs`**

The element should:

1. Accept `(id, item_count, item_height, scroll_handle, render_item)` — same pattern as `UniformGrid` but with an explicit fixed `item_height: Pixels` instead of computing it from width.
2. In `prepaint`, compute `first_visible` / `last_visible` from scroll offset and item height, then render only those items ± overscan.
3. Support `overflow_y: Scroll` internally (like `UniformGrid`).
4. Expose the inner `ScrollHandle` (via `UniformListScrollHandle.0.borrow().base_handle`) so the custom scrollbar can attach.

Simplified structure:

```rust
pub struct UniformList {
    item_count: usize,
    item_height: Pixels,
    scroll_handle: Option<UniformListScrollHandle>,
    overscan: usize,           // default 2
    interactivity: Interactivity,
    render_item: Rc<dyn Fn(usize, &mut Window, &mut App) -> AnyElement>,
}
```

The `prepaint` implementation follows the same pattern as `UniformGrid`:

```rust
// In prepaint:
let content_height = item_height * item_count as f32;
let viewport_start = -scroll_offset.y;
let viewport_end = viewport_start + bounds.size.height;

let first = (viewport_start / item_height).floor() as usize;
let last = (viewport_end / item_height).ceil() as usize;

let start = first.saturating_sub(overscan);
let end = (last + overscan).min(item_count);

for i in start..end {
    let y = bounds.origin.y + item_height * i as f32 + scroll_offset.y;
    let mut item = (render_item)(i, window, cx);
    item.layout_as_root(size(Definite(bounds.size.width), Definite(item_height)), window, cx);
    item.prepaint_at(point(bounds.origin.x, y), window, cx);
    frame_state.items.push(item);
}
```

Register in `components/mod.rs`:

```rust
pub(crate) mod uniform_list;
```

### Step 2: Virtualize the track list

**File: `track_list.rs`**

Current code (simplified):

```rust
div()
    .id("track-scroll")
    .overflow_y_scroll()
    .track_scroll(&self.scroll_handle)
    .child(
        div().children(
            track_data.rows.iter().enumerate().map(|(i, track)| {
                self.render_track_row(i, track, cx)
            }),
        ),
    )
```

Replace with:

```rust
// In TapeRoot fields, change:
//   scroll_handle: ScrollHandle
// to:
//   track_scroll_handle: UniformListScrollHandle

let rows = track_data.rows.clone(); // Arc or Rc would be better long-term
let entity = cx.entity().clone();

uniform_list(
    "track-scroll",
    rows.len(),
    px(32.),  // item_height — matches the current min_h(px(32.)) on track rows
    self.track_scroll_handle.clone(),
    move |index, window, cx| {
        entity.update(cx, |this, cx| {
            this.render_track_row(index, &rows[index], cx)
        })
    },
)
```

**Scrollbar integration:**

The custom scrollbar (`render_scrollbar`) takes a `&ScrollHandle`. Extract it from the `UniformListScrollHandle`:

```rust
let base_handle = self.track_scroll_handle.0.borrow().base_handle.clone();

// Pass to scrollbar:
render_scrollbar(&base_handle, &self.scrollbar_drag, notify_id)
```

**Changes to `root.rs`:**

```rust
// Replace:
use gpui::ScrollHandle;
// With:
use gpui::UniformListScrollHandle;

// In TapeRoot struct:
pub(crate) track_scroll_handle: UniformListScrollHandle,

// In TapeRoot::new:
track_scroll_handle: UniformListScrollHandle::default(),
```

**`render_track_row` signature stays the same** — it still takes `(index, &TrackRowViewModel, cx)` and returns `AnyElement`. No changes needed.

### Step 3: Virtualize the artist list

**File: `artist_list.rs`**

Same approach as the track list. Each artist row has `min_h(px(40.))`.

```rust
let rows = data.rows.clone();
let entity = cx.entity().clone();

uniform_list(
    "artist-list",
    rows.len(),
    px(40.),
    self.artist_scroll_handle.clone(),
    move |index, window, cx| {
        entity.update(cx, |this, cx| {
            this.render_artist_row(index, &rows[index], cx)
        })
    },
)
```

Add to `TapeRoot`:

```rust
pub(crate) artist_scroll_handle: UniformListScrollHandle,
```

Extract the row rendering into a `render_artist_row` method (currently inline in the `.children()` closure).

### Step 4: Add scrollbars to newly virtualized views (optional)

The track list already has a custom scrollbar. The artist list and album grid don't. Once virtualized, adding scrollbars follows the same pattern:

1. Add a `ScrollbarDrag` field to `TapeRoot` for each view that needs one.
2. Wrap the `UniformList`/`UniformGrid` in a `.relative()` container.
3. Add `render_scrollbar(&base_handle, &drag, notify_id)` as a sibling.

### Step 5: Remove the timing diagnostics

Delete the `Instant`/`eprintln!` instrumentation from `track_list.rs` and `root.rs` once the virtualization is confirmed working.

## Gotchas

### `render_item` closure doesn't receive `Context<Self>`

`UniformGrid`'s render callback signature is `Fn(usize, &mut Window, &mut App) -> AnyElement` — it doesn't receive a typed `Context<TapeRoot>`. To access `self` (TapeRoot) inside the callback, use:

```rust
let entity = cx.entity().clone();  // Entity<TapeRoot>

// Inside callback:
entity.update(cx, |this, cx| {
    this.render_track_row(index, &rows[index], cx)
})
```

This is the same pattern used in `album_grid.rs` today.

### Item height must be fixed

`UniformList` assumes all items have the same height. The current track rows use `min_h(px(32.))` with `py_1()` (8px total padding), so actual height is ~32px. The artist rows use `min_h(px(40.))` with `py_2()`.

If text wraps to multiple lines (unlikely with `.truncate()` on all text), the uniform height assumption breaks. Since all text columns use `.truncate()`, this is safe.

Pin the item heights: change `min_h` to `h` (exact height) on the row elements to guarantee uniformity.

### `cx.listener()` still works inside `entity.update()`

Inside the `entity.update(cx, |this, cx| { ... })` block, `cx` is a `&mut Context<TapeRoot>`, so `cx.listener(...)` works exactly as before.

### Scroll position resets on data change

When `library_view` updates (e.g. after search/sort), the scroll handle's offset remains at the old value. This can leave the user scrolled past the end of a shorter list. Reset scroll position when the data changes:

```rust
// In the library_updates subscription:
let _ = this.update(cx, |this, cx| {
    this.library_view = next_view;
    // Reset scroll when data changes:
    this.track_scroll_handle.scroll_to_item(0);
    cx.notify();
});
```

### `UniformListScrollHandle` vs `ScrollHandle`

- `ScrollHandle` — GPUI's basic scroll handle. Used by `div().track_scroll()` and the custom scrollbar.
- `UniformListScrollHandle` — wraps a `ScrollHandle` plus item-size metadata. Used by `UniformGrid` (and the new `UniformList`). Access the inner `ScrollHandle` via `.0.borrow().base_handle`.

The custom scrollbar only needs `ScrollHandle`, so extract it from `UniformListScrollHandle` when passing to `render_scrollbar`.

## Expected result

After virtualizing the track list, render time for 355 tracks should drop from 3–8ms to <0.5ms (rendering ~20 visible rows instead of 355). The CPU spike during scrolling should disappear entirely.