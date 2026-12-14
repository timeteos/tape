# 0016. Navigation: page stacks in the core

- Status: Accepted, implemented; phone checked on Android (Galaxy S9), desktop
  not checked visually, iOS not checked
- Date: 2026-12-04

## Context

Both apps open albums, artists, tags and listings as pages over what the user
was looking at, and go back to it. The phone has three tabs (Home, Library,
Search) and the Add music sheet, each with its own pages; the desktop shows one
listing (chosen in the rail) with albums and artists opened beside it, in the
side panel, or over it.

The core (`tape-app`) computes what each page shows (`CatalogState` and the
library projection). Albums and artists have no identity of their own: their ids
derive from the tracks' names (ADR 0011), so an edit or a sync can make the id a
page was opened with show nothing.

Where the pages are kept decides who handles that. The stacks live in the core,
next to the data: one model, written and tested once, for both apps; the apps
draw it and say what the user did.

## Decision

### 1. What the user sees

1. **Stacks.** Each phone tab has a root screen (Home, the Library menu,
   Search) and a stack of pages over it; the Add music sheet has its own. The
   desktop has one stack, drawn beside the listing (side panel) or over it (full
   view). A page is an album, an artist, a tag or a listing (Tracks, Albums,
   Artists); the desktop's stack holds albums and artists only.
2. **Opening a page pushes it** on the stack shown, whatever opens it: a card,
   tile, row or search result, a menu's Go to album or Go to artist, an artist's
   album, the album's artist, the player. Opening the page already on top (same
   kind and id) does not add a copy; it updates the one on top (a search
   result's highlighted track) and keeps its title, the loaded name. Every
   other page stays on the stack: Home → tag → album → artist, then Back, goes
   artist → album → tag → Home. A listing or tag that opening adds starts at its
   first rows; one uncovered by Back or by showing its stack is as it was left.
3. **The player opens pages on the tab under it.** The player shrinks into its
   bar, uncovering the tab as the user left it; then the page slides in over it.
4. **Back pops exactly one page** and uncovers the one under it as it was: same
   rows, same scroll position, no loading state. On the phone: the header's back
   button, the system back button, the swipe from the left edge; Back on a tab's
   root leaves it to the system. On the desktop: the panel's Back, Escape (after
   clearing a visible track selection) and the mouse's back button; Back on the
   last page closes the panel, and the cross closes all of it.
5. **The tab button.** Pressing the button of the tab shown pops all its pages,
   back to its root. Pressing another tab's button shows that tab as it was left,
   pages included.
6. **The desktop's listing.** The rail changes the listing under the panel and
   leaves the panel's pages as they are. Without the side panel setting, or when
   the window is too narrow for the panel beside the listing, the panel is drawn
   in full view over the listing: then the rail and "Only show local data" close
   it first, since they change what it covers.
7. **One tag page.** A tag's page is the same screen wherever it opens, with its
   sort, its actions menu and Edit (the menu's Edit on a tile opens the page
   already editing). While a tag is being edited, swiping back is off, and
   leaving the page by back, by its tab's button, or by a page opened over it (a
   menu, the player) first asks whether to drop the changes, if there are any.
8. **A page shows once it has its content.** A new page slides in once its rows
   are there (or after a short wait). A screen uncovered by Back shows what it
   showed before it was covered until the core serves it again.
9. **A page whose subject is gone is skipped.** An album, artist or tag with
   nothing left (deleted, synced away, renamed) is removed from its stack when it
   comes on top, and the page under it shows instead. The one exception: the album
   on top whose tracks all moved together to another album (it was renamed)
   becomes that album, keeping its place and scroll. A page that fails to load
   is not removed: its subject is not known to be gone. It stays, and the
   error is published (`AppView::status`); the detail is cleared, unless it
   was that page's (a refresh that failed keeps what the page showed).
10. **The session ends, the stacks go.** Leaving or changing library empties
    every stack.

### 2. The model

The stacks are part of the catalog state (`CatalogState`, one per library
session, so rule 10 needs no code):

```rust
pub struct Navigation { /* stacks, each with its NavigationVersion; shown */ }
pub enum StackId { Home, Library, Search, Picker, Desktop }
pub enum Route { Album(AlbumId), Artist(ArtistId), Tag(TagId), Listing(GroupBy) }
pub struct EntryId(u64);          // unique per push in the session
pub struct Entry {
    pub id: EntryId,
    pub route: Route,
    /// The page's name, from what opened it, then from what the core loaded.
    pub title: String,
    /// The track a search result pointed at, shown highlighted.
    pub track: Option<TrackId>,
}
```

`CatalogState` holds every stack (`StackId` → `Vec<Entry>`, top last, each
with its version) and the stack shown (`Option<StackId>`, none until an app
shows one), in `Navigation`. The phone uses `Home`, `Library`, `Search` and
`Picker`; the desktop uses `Desktop`, which it shows when a library session
starts.

Each stack has a `NavigationVersion` (ADR 0015, `Navigation::version(stack)`),
which changes when an entry is added to it or removed from it, and only then:
by a command, or by the projection removing an entry whose subject is gone.
Showing a stack, a loaded title, a rename followed or a new track on the page
on top change no version. `AppView::navigation` publishes them.

Commands (`CatalogCommand`), each one `update_catalog_state`. Only `Push`
carries a version, its stack's, and is dropped if the stack's entries changed
since: a second tap before the first page arrives adds no second page, and a
push from a session that ended does nothing. `Close` names its entry, unique in
the session, so a second Back for the same page does nothing. What does not
change the pages a tap was made on (showing another tab, opening the Add music
sheet, a title loading) never drops it.

| Command | Effect |
|---|---|
| `Push { version, stack, route, title, track }` | If the top of `stack` has the same route, updates that entry's track and keeps its title; otherwise pushes a new entry. Does not show `stack`. A listing or tag it adds on the stack shown starts at its first rows, even if it is the one already listed. |
| `Close { stack, entry }` | Removes `entry` and the entries over it. Nothing if `entry` is not in `stack`. |
| `CloseAll(stack)` | Empties `stack`. |
| `ShowStack(stack)` | Shows `stack`. |
| `Show(RequestType)` | Sets the listing (the desktop's rail). |

### 3. What the core computes

From the stack shown:

- **The listing** (`AppView::catalog`, `CatalogViewModel`: Home, tracks of a tag
  or of the library, albums, artists): the topmost `Tag` or `Listing` route of
  the stack; with none, `Home` for the Home stack; otherwise the listing stays as
  it is (the Library and Search roots, the sheet's root, the desktop, whose
  listing is set by `Show`). It changes only when that choice changes, so Back
  from an album to the tag under it computes nothing for the listing, and a
  listing comes back at the window it was left with (`CatalogState::left`).
- **The detail** (`AppView::detail: Option<Detail { entry: EntryId, item:
  DetailViewModel }>`, `DetailViewModel` = album or artist view): the top entry
  of the stack shown, when it is an album or an artist; none otherwise.

The library projection resolves the top of the stack shown before computing:

```mermaid
flowchart TD
  T["top entry of the stack shown"] --> K{route}
  K -- "album / artist" --> L["load it"]
  L -- "has tracks" --> P["publish the detail"]
  L -- "no tracks, album: all tracks last shown<br/>moved to one album" --> F["replace the entry's route,<br/>same entry id"] --> P
  L -- "no tracks" --> R["remove the entry"] --> T
  L -- "load failed" --> E["keep the stack, publish the error,<br/>clear another entry's detail"]
  K -- "tag" --> G{"tag exists?"}
  G -- yes --> Q["the tag's listing"]
  G -- no --> R
  K -- "listing" --> Q
```

Only the top is checked (rule 9): entries under it are checked when they come on
top. The resolved stacks are written back into `CatalogState` by
`publish_catalog_for`, under the lock that checks the state is still the one
computed for, so what is published never disagrees with the state. When a page
loads, its entry's title becomes the loaded name (album, artist or tag name).

`AppView::navigation` publishes the stacks and the stack shown, at every state
change. The detail and the listing follow when computed: an entry can be on
top before its detail arrives (rule 8 waits for it).

### 4. The desktop

- The desktop sends `ShowStack(Desktop)` when a library session starts.
  `TapeRoot::open_detail(page, title)` sends `Push { stack: Desktop, … }` with
  the Desktop stack's version last published; Back sends `Close` for the entry
  drawn, else for the top (a page loading or that failed to load); the cross
  sends `CloseAll(Desktop)`.
- The panel draws one detail, the last published, and everything about the
  panel follows its entry: the item, the scroll handle (one per `EntryId`,
  allocated when the entry first gets its detail, so Back finds the page as it
  was), the Back control (present when an entry is under the one drawn) and its
  label (that entry's title), and the entry Back closes. It is drawn while that
  entry is in the `Desktop` stack or was the one just closed by Back, whose
  detail and handle stay until the uncovered entry's detail arrives (a second
  Back meanwhile is for that closed entry, and does nothing) or the core
  clears the detail (the uncovered entry failed to load); never for a
  panel closed by `CloseAll`, so a new page does not flash the old one. The card
  or row highlighted is the drawn detail's, and none while the stack is empty.
- Whether the panel is in full view follows the window's room and the stack
  having an entry, not the detail having arrived: a page still loading already
  covers the listing in full view, with its bar (Back and the cross), and
  choosing a listing closes it.
- The side panel setting only chooses where the panel is drawn: beside the
  listing or in full view (`SidePanel::full_view`, a rendering choice).

### 5. The phone

- The tab bar sends `ShowStack` for the tab shown; a screen sends `Push` on its
  own stack (a route screen on its tab's, a tab's root on the tab's, the Add
  music sheet's on `Picker`); Back, the swipe and the system button send
  `Close` with the entry's id; the tab button sends `CloseAll`. `Push` carries
  `snapshot.navigation.versions[stack]`, read when the user acted (after the
  leave guard, if one asked). The bridge runs calls concurrently, so the app
  sends its navigation commands one after the other: they reach the core in
  the order the user made them.
- **Leave guards** stay in the app: a tag being edited registers a guard for its
  entry id. Before `Push`, `Close` or `CloseAll` on a stack, the app asks the
  guard of that stack's top entry, if it has one, and sends the command once
  the guard lets it. Updating the page on top (rule 2) and showing another tab
  ask no guard.
- **The player** asks the guard, shrinks, then sends `Push` on the stack shown
  with that stack's version from before the shrink, unless another stack is
  shown by then; if the session changed meanwhile, the core drops it. The
  stack shown is kept by the app only for the player and the sheet.
- **The Add music sheet** is the `Picker` stack: opening it sends
  `ShowStack(Picker)`; its pages are pushed there; closing it sends
  `CloseAll(Picker)` and `ShowStack` for the tab under it, whose listing comes
  back by section 3.
- **PageStack** draws a stack from `AppView::navigation`, one screen per entry
  keyed by its `EntryId`, so a push or a pop never remounts a screen under it.
  A route screen keeps the last content it got for its entry (the detail with
  its entry id, or the listing matching its route), so an uncovered screen
  shows it until the core serves it again. Screens deeper than the one under
  the top are frozen (`react-freeze`).
- A tag page's edit request (the menu's Edit on a tile) is the app's: it is
  set when the push is sent, and forgotten if the library session changes; the
  page it opens takes it to start editing.
- An album page's credit opens the artist's page on its stack (rule 2); the
  album's artist is in the detail, plain text when it has none.
- **Readiness** (rule 8) is the page's content being there, not the status's
  error, which is the session's and is not shown inside pages.

## Alternatives considered

- **Stacks in each app, one detail slot in the core.** The core would show
  whatever the app asks and report a page that came out empty; each app (Rust
  on the desktop, TypeScript on the phone) would keep its stacks, remove what
  the core reports gone, ask for the next page and ignore reports about a page
  no longer on top. The same rules written twice, with a round trip per gone
  page.
- **Following every page through edits.** Rewriting the ids of every entry when
  an edit or a sync changes them; the edit would have to know the stacks, for a
  case users rarely meet (rule 9 skips the page instead).
- **Pages in Expo Router stacks** (phone). Pages would carry their data through
  URL parameters, with duplicated route files per tab and the native slide
  instead of the app's.

## Consequences

- One navigation model for both apps, tested in Rust; the phone's navigation
  store and catalog driver become a thin dispatch of commands and guards.
- A page renamed or deleted while covered is skipped when uncovered.
- Pushing is asynchronous for the apps: a page appears once the state comes back,
  which rule 8 already waits for.
