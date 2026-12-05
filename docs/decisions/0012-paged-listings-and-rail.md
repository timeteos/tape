# 0012. Paged listings and their rail

- Status: Proposed; implemented (desktop and mobile rails checked by hand)
- Date: 2026-11-17

## Context

A library can hold a million tracks, and nearly as many albums or artists.
The catalog shows three listings of it: tracks, albums and artists. Each one
is narrowed by a filter (the selected tags, "only on this device") and put
in order by a sort (up to three keys, each going up or down; artists always
by name).

Each listing has a rail beside it. The rail shows what lies along the whole
listing and jumps to any part of it.

The question: how does a listing reach the UI, so that memory and query
time depend on the screen and not on the library, while the rail still
describes the whole listing?

## Decision

The catalog state of a listing is four things: its group (tracks, albums or
artists), its filter, its sort, and the range of rows the UI asks for
(`Listing` in `crates/app/src/state/catalog_state.rs`). From them the app
answers with one view (`TracksViewModel`, `AlbumsViewModel`,
`ArtistsViewModel`) made of two parts:

- **The window.** The rows in the range, at most `MAX_ROWS` (1024), read
  with `LIMIT`/`OFFSET` in the listing's order. Everything attached to a row
  (cover, file status, file counts) is looked up for those rows only. The
  view also carries the listing's total number of rows (`total_count`), the
  rows' place in it (`visible_range`) and its totals (duration, bytes on
  this device).
- **The rail** (`ListingRail`). At most 50 ticks (`RAIL_TICKS`) evenly
  spaced over the whole listing. Each tick is the value of the first sort
  key at one row. With it come the rail rows: the rows around each tick, so
  that a drag along the rail shows rows at once.

```mermaid
sequenceDiagram
    participant U as UI
    participant A as App (catalog projection)
    participant C as Catalog (SQL)

    U->>A: Show(RequestType) / SortAlbums
    A->>C: count rows ∥ totals (reuses totals on sort)
    A->>C: window query (LIMIT 1024 OFFSET 0)
    A-->>U: view: total, totals, rows 0..1024 (no rail yet)
    A->>C: rail query, then the rail rows' display rows
    A-->>U: same view with its rail and rail rows
    U->>U: scrolls to row 5,000
    U->>A: SetRange(4,488..5,512)
    A->>C: window query for uncovered slice only (reuses overlap)
    A-->>U: same total, totals and rail; spliced rows 4,488..5,512
```

### The window

- `SetRange { version, range }` asks for other rows of the listing identified by
  `version` (`CatalogVersion`, see ADR 0015). `CatalogState` remembers the last
  `Listing` (its structural spec and `range`) when leaving each view in the
  session. `Show(RequestType)` restores the requested view's last range if its
  spec (view, sort, and `local_only`) still matches (or starts at row 0 with the
  last window length when seen for the first time or when its sort/`local_only`
  changed), so returning to a scrolled listing loads the right window on the
  first query. Changing a listing's sort or `local_only` bumps `CatalogVersion`
  and restarts at row 0. A `SetRange` (or `SortTracks` / `SortAlbums`) whose
  `version` does not match the active `CatalogState`'s version (or arrives while
  a page is open) is dropped.
- The UI asks for a window around the rows on screen, and does not ask again
  while those rows are inside the window it last asked for. It draws a
  placeholder for a row that is not loaded.
- The phone keeps the scroll offset of each (tag selection, listing kind,
  sort) in memory for the session (`ScrollMemory`), and puts a list back at
  it when that listing shows again: the core's restored window says which
  rows are loaded there, the offset says where the list is. An album or
  artist page opens over its screen instead of replacing it, so the screen
  and its lists keep their scroll for the way back.
- Album and artist pages are not paged: each holds a single album or artist.

### The rail

- **Spacing.** For a listing of `total` rows, the step is
  `ceil(total / 50)` (1 for an empty listing). The ticks are rows
  `0, step, 2·step, …`, so there are `ceil(total / step)` of them, never
  more than 50. A listing of 50 rows or fewer has one tick per row. A tick
  sits at `row / total` of the rail's height, which spaces the ticks evenly.
- **Query.** `Catalog::track_rail`, `album_rail` and `artist_rail` run one
  SQL query each:

  ```sql
  SELECT value, id, rank FROM (
    SELECT <first sort key's value> AS value, id,
           row_number() OVER (ORDER BY <the listing's order>) - 1 AS rank
    FROM <the listing's FROM, JOIN and WHERE>
  ) WHERE <rank is near a tick or the end> ORDER BY rank
  ```

  The order is built by the same function as the window query's
  (`track_order_fields`, `album_order_fields`, `ARTIST_ORDER_FIELDS`),
  collations, directions and the final tie-break on the id included. Tick
  `i` is therefore exactly the row the window query returns at offset
  `i·step`. A filtered album listing numbers its group rows
  (`albums JOIN tracks … GROUP BY albums.id`) the same way.
  The same pass samples the ids of the rail rows: 8 rows before each tick
  (the start of its line in a grid), `TapeAppConfig::rail_rows` from each
  tick on, and as many at the end. The app then loads their display rows
  and keeps them by rank (`ListingWindow::rail_rows`). `rail_rows` is what
  a screen of the app's longest listing shows: 48 on the desktop, 24 on a
  phone.
- **What a tick says.** The value of the first sort key at that row, typed
  (`SortValue`: text, year, duration), so each UI formats it:

  | Listing | First sort key | Tick value |
  |---|---|---|
  | tracks | title, album | the title, the album title |
  | tracks | artist | the artist's name, as shown (the listing sorts by its sort name) |
  | tracks | year, duration | the year, the duration |
  | tracks | track number, tag order | none: the tick is drawn without a label |
  | albums | artist, title | the album artist's name, the album title |
  | albums | year | the album's year |
  | artists | (name) | the name |

  A row with no value (no year) has a tick without a label.
- **When it is read.** When the filter, the sort (any of its keys) or the
  library's data changes. Paging the same listing keeps the rail and its
  rows, as it keeps the totals (`catalog::Known`). It is read after the
  listing's first rows are published, by the same projection
  (`projection::publish_rail`), which publishes it into that view if it is
  still shown: a listing comes up without waiting for its rail, which
  appears a moment later.
- **What the UI does with it.** The UI places the ticks and finds the
  current one itself: the tick of the first row on screen, `row / step`. The
  app cannot: the range it receives is the loaded window, wider than what
  the screen shows.

### The desktop rail

`apps/desktop/src/components/rail.rs` draws the rail of the three listings:

- On the left edge of the listing, vertically centered, 80% of its height.
  It has no thumb, and is not drawn when the content does not scroll.
- The current tick is wider and stronger than the others.
- Under the pointer, the ticks grow with their distance to it, up to three
  ticks away, and a card beside the rail shows the label of the nearest
  tick (none for a tick without a label). Durations read `mm:ss` (`h:mm:ss` from an hour).
- A click puts the nearest tick's row at the top (its line, in the album
  grid, after the grid's top padding). Pressing and dragging keeps jumping to the tick nearest to the
  pointer until the button is released. During a drag, the list draws the
  rail rows and asks for no window until release.

The play queue panel is not a catalog listing: it has a plain scrollbar
(`components/scrollbar.rs`).

### The mobile rail

`apps/mobile/src/components/Rail.tsx` draws the same rail on the edge selected
in Appearance → Catalog scrollbar (`RailSide`: by default on the right on a
phone, on the left on desktop). Tracks, Albums and Artists use
`CatalogViewport`, which virtualizes from a logical line count and looks
up data only at rendered indices. The Library landing screen uses the same
viewport with plain scrolling and reads tag tiles from the session's tag
snapshot. The lists hide the native scroll indicator:

- **Data.** The bridge sends `ListingRail` with each of the three listings
  (`RailDto`: `step`, and one label or `null` per tick). The labels are
  formatted in Rust, as the desktop's card does: durations `mm:ss` (`h:mm:ss`
  from an hour), years, text. The rail rows go in their own field
  (`railRows`), reduced to what a drag shows (`RailRowDto`: title,
  subtitle, duration, cover, whether the file is here); like every field,
  it is sent only when it changes, so paging does not send it again.
- **Place.** The Library's heading, Play bar and tab row cover the top of
  every list until it scrolls (the heading and the Play bar scroll away with
  it). On the phone the heading's height depends on the selection (a tag's
  picture and description): it is measured, and the lists, the rail and the
  scroll memory take that height as their top. The rail's ticks cover 80% of the part of the list that shows under
  them, centered: the rail grows as the heading and Play bar scroll away.
  While a finger is on it, it keeps its place, so that a jump does not move
  the ticks under the finger. It is not drawn when the list's content is not
  taller than the list.
- **Rows.** The jump needs the offset of a row, so every row of a list has a
  fixed height (a line of two albums, whatever its covers or captions): tick
  `i` goes to offset `top + floor(i·step / columns) · rowHeight`, held within
  the scrollable range. The current tick is that of the first line on screen.
- **Touch.** The lists leave the rail's width free on its side. A tap on the
  rail puts the nearest tick's row at the top (the first tick, the top of the
  list). A vertical drag keeps doing so. A sideways swipe belongs to the
  pager. Ticks grow inward near the finger, and a card on the list side of
  the rail shows the nearest tick's label, with a light haptic when it
  changes. A drag does not move the list: an overlay of light rows (no
  gestures, menus or subscriptions), one per line of the screen, mounted
  once the list is up, shows the rail rows at the tick under the finger,
  at most once a frame; a new tick changes their props in place and mounts
  nothing. On release the list jumps once under the overlay and asks for
  its window there; the overlay goes once the list's rows are loaded, or as
  soon as the list is dragged. Measured on a Galaxy S9 (6,641 tracks, six
  fast sweeps): p95 frame time 81–101 ms → 40–46 ms, no row missing during a
  drag; on a Galaxy A3 (6,884 tracks): p95 101–250 ms → 69–73 ms, rows
  missing for 0.2 s → never.

- **To do: the rail held by a finger.** A drag that starts with the heading
  and Play bar shown keeps the rail where it was, under them, while the jumps
  scroll them away: a gap shows above the rail until the finger lifts, and
  only then does the rail grow into it. Growing it during the drag would move
  the ticks under the finger, and the first tick goes back to the top, which
  brings the heading back. A fix needs a rule for both, for example collapsing
  the heading as a drag starts (and the first tick going to the first row
  under the collapsed block, not to the top) so that the rail's place is
  final from the first touch.

## Alternatives considered

- **`NTILE(64)` and `MIN(value)` per bucket.** `MIN` is the last row of a
  bucket when the sort goes down, and with a collation or a tie-break it can
  be a value that is not at the bucket's first row. The ticks would not be
  the rows a click goes to. `row_number()` gives that exact row.
- **Materialized views, or a sparse index kept up to date.** A view is fixed
  SQL, while the rail depends on the filter (any set of tags) and the sort.
  One view per combination is not possible, and the filtered cases would
  still need the query. Keeping quantiles up to date costs as much as
  computing them: inserting one row near the top moves every boundary after
  it. The query is one ordered pass reading one column, run when the filter,
  sort or data changes, never while scrolling. If it is too slow on a large
  library, the measurement (`tests/performance.rs`) will say so.
- **Section marks (where each first letter or year starts).** These are
  uneven: one mark per letter, gathered where names crowd, and none for
  durations. They also say less than a value.
- **The app marks the current tick from the range.** The range is the
  loaded window, so the mark would move in jumps of up to 1024 rows.
- **Albums and artists read whole.** Memory and query time would then grow
  with the library, not with the screen.

## Consequences

- One more query runs whenever a listing's filter, sort or data changes. Its
  cost grows with the size of the listing, as the count and totals already
  do.
- Every listing needs a count query and a paged read, and every UI list
  is virtualized and asks for windows.
- A new sort key needs a tick value: its column, or none.
