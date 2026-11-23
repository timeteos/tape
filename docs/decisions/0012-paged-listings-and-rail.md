# 0012. Paged listings and their rail

- Status: Proposed; implemented (desktop rail checked by hand; mobile pages albums and artists but draws no rail)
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
- **The rail** (`ListingRail`). At most 64 ticks (`RAIL_TICKS`) evenly
  spaced over the whole listing. Each tick is the value of the first sort
  key at one row.

```mermaid
sequenceDiagram
    participant U as UI
    participant A as App (catalog projection)
    participant C as Catalog (SQL)

    U->>A: ShowAlbums / SetTagFilter / SetAlbumSort
    A->>C: count rows and totals
    A->>C: rail query (one ordered pass, keeps 1 row in step)
    A->>C: window query (LIMIT 1024 OFFSET 0)
    A-->>U: view: total, totals, rail, rows 0..1024
    U->>U: scrolls to row 5,000
    U->>A: SetRange(4,488..5,512)
    A->>C: window query only
    A-->>U: same total, totals and rail; rows 4,488..5,512
```

### The window

- `SetRange { listing, range }` asks for other rows of `listing`
  (`ListingPlace`: tag selection, listing kind, and an ordering epoch).
  `CatalogState` remembers the last range asked for each `(tag selection,
  listing kind)` in the session: switching listings (`ShowTracks`,
  `ShowAlbums`, `ShowArtists`) or changing `SetTagFilter` restores that
  listing's last range (or starts at row 0 with the last window length when
  seen for the first time), so returning to a scrolled listing loads the right
  window on the first query. Changing a listing's sort drops its remembered
  range and bumps its epoch; changing `SetLocalOnly` drops all remembered
  ranges and bumps the epoch. A `SetRange` whose `listing` does not match the
  active listing (or arrives while a page is open) is dropped.
- The UI asks for a window around the rows on screen, and does not ask again
  while those rows are inside the window it last asked for. It draws a
  placeholder for a row that is not loaded.
- Album and artist pages are not paged: each holds a single album or artist.

### The rail

- **Spacing.** For a listing of `total` rows, the step is
  `ceil(total / 64)` (1 for an empty listing). The ticks are rows
  `0, step, 2·step, …`, so there are `ceil(total / step)` of them, never
  more than 64. A listing of 64 rows or fewer has one tick per row. A tick
  sits at `row / total` of the rail's height, which spaces the ticks evenly.
- **Query.** `Catalog::track_rail`, `album_rail` and `artist_rail` run one
  SQL query each:

  ```sql
  SELECT value FROM (
    SELECT <first sort key's value> AS value,
           row_number() OVER (ORDER BY <the listing's order>) AS n
    FROM <the listing's FROM, JOIN and WHERE>
  ) WHERE (n - 1) % :step = 0 ORDER BY n
  ```

  The order is built by the same function as the window query's
  (`track_order_fields`, `album_order_fields`, `ARTIST_ORDER_FIELDS`),
  collations, directions and the final tie-break on the id included. Tick
  `i` is therefore exactly the row the window query returns at offset
  `i·step`. A filtered album listing numbers its group rows
  (`albums JOIN tracks … GROUP BY albums.id`) the same way.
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
  library's data changes. Paging the same listing keeps the rail, as it
  keeps the totals (`catalog::Known`).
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
  pointer until the button is released.

The play queue panel is not a catalog listing: it has a plain scrollbar
(`components/scrollbar.rs`). Mobile does not draw the rail.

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
