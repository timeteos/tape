# 0016. Mobile navigation: one page stack per tab

- Status: Accepted, implemented; checked on Android (Galaxy S9), not on iOS
- Date: 2026-12-03

## Context

The phone app has three tabs (Home, Library, Search) and screens over them
(Now playing, Settings). Albums, artists, tags and Library listings open as
pages that slide in from the right over the screen they were opened from.

The core has one catalog view for the whole app (`CatalogState` in
`tape-app`): a base listing (Home, a tag's tracks, Tracks, Albums, Artists)
and at most one album or artist page over it. Every tab draws from that one
view, so whatever is on screen has to put the catalog on its own view.

The rules for opening a page, going back, and driving the catalog live here,
so that every way into a page (a card, a row, a menu's Go to album, a search
result, the player) behaves the same.

## Decision

### 1. What the user sees

1. **A stack per tab.** Each tab has a root screen (Home, the Library menu,
   Search) and a stack of pages over it. A page is an album, an artist, a tag,
   or a Library listing (Tracks, Albums, Artists).
2. **Opening a page pushes it on the tab shown.** Whatever opens it (a tap on
   a card, tile, row or search result; a menu's Go to album or Go to artist; an
   artist's album; the player), the page slides in from the right over the
   screen on top of that tab's stack. Nothing else shows in between: no other
   tab, no other screen of the tab.
3. **The player opens pages on the tab under it.** The player shrinks into
   its bar, uncovering the tab as the user left it; then the page slides in
   over it, as in rule 2.
4. **Back pops exactly one page.** The header's back button, the system back
   button and the swipe from the left edge all close the page on top and
   uncover the screen under it as it was: same rows, same scroll position, no
   loading state and no flash of another screen. Back on a tab's root leaves
   it to the system.
5. **Every page stays on the stack.** Home → tag → album → Go to artist, then
   back, goes artist → album → tag → Home. The only exception: opening the page
   already on top (same kind and id) does not stack a copy; it updates the one
   on top (a search result's highlighted track).
6. **The tab button.** Pressing the button of the tab shown pops all its pages
   at once, back to its root: the top page slides out over the root. Pressing
   another tab's button shows that tab as it was left, pages included, and a
   tag being edited there stays in its edit.
7. **One tag page.** A tag's page is the same screen wherever it opens, with
   its sort, its actions menu and Edit (the menu's Edit on a tile opens the
   page already editing). While a tag is being edited, swiping back is off,
   and leaving the page by back, by its tab's button, or by a page opened over
   it (a menu, the player) first asks whether to drop the changes, if there are
   any. Dropping them ends the edit; keeping them leaves everything where it
   was, the player included.
8. **A page shows once it has its content.** A new page slides in once its
   rows are there (or after a short wait). A screen uncovered by Back shows
   what it showed before it was covered until the catalog serves it again.
9. **A page whose subject is gone closes.** An album, artist or tag removed
   (by a sync, a delete) while its page is on top closes that page; one under
   other pages closes when it is uncovered.
10. **The session ends, the stacks go.** Leaving or changing library empties
    every stack.

### 2. The model

```mermaid
flowchart LR
  subgraph Nav["apps/mobile/src/navigation"]
    S["store<br/>shown tab, a stack per tab,<br/>leave guards, catalog override"]
    D["catalog driver<br/>(one, in the tabs layout)"]
    T["TabStack × 3<br/>PageStack: root + entries"]
  end
  TB["Tab bar (Expo Router)"] -- "setShown(tab)" --> S
  P["Now playing"] -- "openFromPlayer(route)" --> S
  R["Screens: cards, rows, menus"] -- "open(route)" --> S
  M["Add music sheet"] -- "override target" --> S
  S --> T
  S --> D
  D -- "one command per target" --> Core["tape-app CatalogState"]
  Core -- "snapshot.library" --> T
```

- **Routes.** `Route` is a typed union: `{ kind: "album" | "artist", id, title,
  highlightTrackId? }`, `{ kind: "tag", id, title, edit? }`,
  `{ kind: "listing", group }`. A stack entry is `{ key, route }`; the key is
  unique per push, so the same album twice in a stack is two entries, and an
  entry is closed by its key, never by "whatever is on top".
- **The store** (`navigation/store.ts`) is a plain module read through
  `useSyncExternalStore`: the player, menus and tabs reach it without props or
  route parameters, and Expo Router only keeps the tabs and the screens over
  them. It holds the shown tab, the stacks, the leave guards and the catalog
  override, and is the only code that changes them:
  - `open(route)` pushes on the shown tab (or updates its top, rule 5);
  - `close(tab, key)` pops that entry and those over it; `back(tab)` closes
    the top; `toRoot(tab)` empties the stack;
  - `setShown(tab)` is called by the tab bar from the navigator's state, the
    one authority on which tab is shown;
  - `reset()` runs when the library session changes (rule 10).
- **Leave guards.** A tag being edited registers a guard for its entry:
  `(leave: () => void) => void`. `back`, `toRoot`, `close` and `open` on a
  stack whose top has a guard call it first, and act only once it calls
  `leave` (after the user dropped the changes, or at once when there are
  none); the guard ends the edit before calling it. Showing another tab calls
  no guard.
- **The player.** `openFromPlayer(route, shrink)` asks the guard of the shown
  tab's top while the player is still up; once it may leave, the player
  shrinks, and the push happens when the player's screen is gone. A refusal
  leaves the player as it was.
- **PageStack** (`navigation/PageStack.tsx`) draws a root and its entries as
  flat siblings, each keyed by its entry's key (the root by a fixed one), so a
  push or a pop never remounts a screen under it. The top entry slides in from
  the right once ready (`usePageReady`), the one under it moves aside and
  darkens, and only the top takes the swipe back. A closing entry stays drawn
  until it is out. Screens deeper than the one under the top are frozen
  (`react-freeze`): neither their props nor the snapshot render them again
  until they come up under the top. The one directly under the top is never
  frozen: a swipe uncovers it on the UI thread, before React could thaw it.
- **TabStack** (`navigation/TabStack.tsx`) puts a tab's root and its stack in
  a `PageStack`, takes the system back button while the tab is shown and has
  pages, and calls `toRoot` on its tab button (`useTabRoot`). An entry's back
  label is the title of the entry under it, or the tab's name.
- **Route screens.** One component per route kind, used by every tab:
  `CatalogPage` (album, artist), `TagPage` (tag, with its edit, its guard and
  the Add music sheet), `ListingPage` (Tracks, Albums, Artists). They open
  pages with `open` and keep no pages of their own. Each keeps the last
  content the catalog gave for its route, so a screen uncovered by Back never
  shows a loading state; its actions that need the catalog's version (sort,
  rows asked for, Play of a listing) use the version of the rows they show and
  are off while those rows are not live. An album's or artist's Play and
  Shuffle use `playCollection`, which does not depend on the catalog view.

### 3. Driving the catalog

One driver (`navigation/catalog.ts`), mounted once in the tabs layout, owns
the catalog's commands. Its target is the override while the Add music sheet
is open, otherwise the top of the shown tab:

| Target | Command |
|---|---|
| Home's root | `showHome` |
| Library's or Search's root | none (the catalog stays as it is) |
| a tag | `showTag` |
| a listing | `showGroup` |
| an album | `showAlbum` |
| an artist | `showArtist` |

A base command (`showHome`, `showTag`, `showGroup`) also closes the core's page,
and an album or artist does not depend on the base under it, so one command
per target is enough. The driver sends the command of the latest target only,
one at a time; a target that changes while a command runs is sent after it,
and one that changes back meanwhile is not sent at all. It does not send a
command for the target it last sent successfully, and forgets that target
when the override starts or ends, so the tab's view comes back after the
sheet. The sheet keeps its own small stack (a `PageStack` with local state)
and sets the override to its top. A command that fails is not sent again on
its own: the page waiting for it shows the error and Try again
(`retryCatalog`). When the session ends, the driver forgets what it sent and
what it wanted; a command still running then sends nothing after it.

A route screen treats the catalog's data as its own only when it matches its
route (an album's detail with that album's id; a tag's tracks when
`listingTags` is that tag; a listing when its kind matches and `listingTags`
is `null`); otherwise it shows what it last showed. An album or artist is
gone, and its page closes (rule 9), when the catalog serves it without its
subject, or when the core closed it (it serves a listing again after it had
served the page), and only while the driver's target is that page: on
another tab, under a page or under the sheet, the catalog shows something
else for other reasons.

```mermaid
sequenceDiagram
  participant U as User
  participant P as Now playing
  participant S as Store
  participant H as Home stack
  participant D as Driver
  participant C as Catalog (core)
  Note over H: [tag]
  U->>P: tap the album
  P->>S: openFromPlayer(album)
  S->>S: guard of the tag? none
  P->>P: shrink into the bar, screen gone
  S->>H: [tag] → [tag, album]
  D->>C: showAlbum(album)
  C-->>H: snapshot: albumDetail
  H->>H: album slides in over the tag
  U->>H: back
  H->>S: close(home, album key): [tag]
  D->>C: showTag(tag)
  Note over H: the tag shows its last rows until the catalog serves them
```

## Alternatives considered

- **Pages in Expo Router stacks** (a stack navigator per tab). Back and the
  swipe come with it, but pages would carry their data through URL
  parameters, duplicated route files per tab, the native slide instead of the
  app's (the screen under moving aside and darkening, the page waiting for its
  rows), and the player would still push by URL into a sibling navigator.
- **Per-screen page state** (each tab keeps its page, an album over an artist,
  a page sent by the player through route parameters). Every way into a page
  was its own code path, and Back went where that path's state said, not
  where the user was.
- **A base then a page per target** (the tag, then the album over it). The
  album does not need the base; sending it first costs a query and a
  transient snapshot, and races the page's command.
