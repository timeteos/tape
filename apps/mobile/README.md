# Tape Mobile

Cross-platform mobile app (Android & iOS) for [Tape](../../README.md), a personal music player with local library sync between devices.

## Quick Start

```bash
# Install dependencies
bun install --frozen-lockfile

# Run on Android (requires connected device or emulator)
npx expo run:android

# Regenerate native projects after adding native modules
npx expo prebuild --platform android --clean
```

The mobile app is pinned to `bun@1.4.4` via `packageManager` and `bun.lock`.
Run Expo commands from `apps/mobile`, because this repository does not have a
root Expo project.

### Wireless debugging (no USB cable)

1. Phone → Settings → Developer options → Wireless debugging → Enable
2. Tap "Pair device with pairing code"
3. `adb pair <ip>:<pairing-port>` then enter the code
4. `adb connect <ip>:<port>` (the port under "Wireless debugging", not the pairing port)

---

## Architecture

This is an **Expo** (React Native) app that shares business logic with the desktop Tape app via native modules bridging into Rust crates.

```
apps/mobile/
  app/                    # File-based routing (Expo Router)
    _layout.tsx           # Root layout (stack: tabs, settings and now-playing modals; setup when there is no library)
    settings/             # A sheet from the bottom, opened from Home's gear; its pages push inside it
      index.tsx           # Library, notifications, listening, storage, kept tags
      library-info.tsx    # Devices and sync status, with an action to leave the library
      listening.tsx       # Listening statistics by week, month, year or all time
      storage.tsx         # Storage management
    now-playing.tsx       # Player over the tabs: Now playing, with the Tracklist as its second page
    setup.tsx             # Join a library with a pairing code
    (tabs)/               # Tab screens
      index.tsx           # Home
      library.tsx         # Library: its title picks the tags to show; Songs / Albums / Artists
      search.tsx          # Search
  src/
    components/
      PlayerBar.tsx       # The player above the tab bar; a tap opens Now playing
      NowPlaying.tsx      # The Now playing page: track, SeekBar, transport
      SeekBar.tsx         # Seek bar of the player
      Tracklist.tsx       # The tracklist: history, current, next up, queue
      CatalogPage.tsx     # Album or artist page, shared by Home, Library and Search
      CatalogPager.tsx    # Horizontal paging between the Library's lists
      PageLayer.tsx       # An album or artist page opens over its screen, which stays mounted under it
      scrollMemory.ts     # The scroll of a Library list: its offset for the top of the Library, kept per tag selection and sort
      Rail.tsx            # The rail of the Songs, Albums and Artists lists (ADR 0012): ticks along the listing, a touch jumps
      CatalogHeading.tsx  # The Library's heading: a tag's picture, description and download button, or the counts
      CollapsingCatalog.tsx  # The Library's heading (measured), Play bar and tabs over its lists: the heading scrolls away with the active list
      AlbumsList.tsx, ArtistsList.tsx, VirtualizedTrackList.tsx, useWindowedRows.ts
                          # The Library's lists
      TagFilterSheet.tsx  # The sheet of the Library's title: what to show (all music, tags, untagged), as tiles
      albumGrid.ts        # The size of an album's cover in the grid, which the tag tiles share
      SelectionTransition.tsx  # The fade between two tag selections of the Library's content
      Downloads.tsx       # Download buttons and the file actions sheet
      Sheet.tsx           # The sheet frame and rows the action sheets share
      TagSheets.tsx       # The tag pages of those sheets: pick, create, rename, describe, delete
      Pill.tsx, SharedIcon.tsx, theme.ts
    tape/                 # client.ts (bridge client), snapshot hook, DTO types, and the helpers of
                          # downloads, tags, devices and tab focus
  assets/                 # Images, fonts
  native/                 # tape-mobile: Rust entry point and Expo bindings
```

### Native Modules

Feature modules live beside their Rust features in `crates/`, linked as Bun links.
The app's Rust entry point and Expo bindings live in `native/`, linked as
`tape-mobile-bridge`. Expo autolinking finds it through that dependency and
searches the feature folders; Metro watches `crates/` and the app root.

After creating or modifying a native module:
1. Run `bun install --frozen-lockfile` (installs the local packages)
2. Run `npx expo prebuild --platform android --clean` (regenerates native project)
3. Rebuild with `npx expo run:android`

Metro cache may need clearing after module changes: `npx expo start --dev-client --clear`

### `../../crates/net/network/`

Member discovery is Rust's on both platforms; only its transport differs
(ADR 0004, section 6). Android holds a process-wide Wi-Fi multicast lock for
Rust's own mDNS sockets, with the permissions declared by this feature's
manifest; the bridge acquires it before starting Rust networking. iOS goes
through the system's Bonjour from Rust, with nothing in Swift. Joining does not
scan for libraries: the desktop's invitation code carries its address. The
legacy NSD experiment and the empty `TapeDiscovery` Swift module are not used.

### `native/`

The `tape-mobile` Rust package assembles the phone app, alongside its Expo
bindings. The JS package remains `tape-mobile-bridge` and the Expo module remains
`TapeMobileBridge`. Feature implementations stay in `crates/`.

On Android it:
- compiles the Rust crate as `libtape_mobile.so` for Android ABIs;
- loads the shared library from Kotlin;
- opens the `tape-app` `TapeApp` with Android-provided services and app-private storage paths;
- exposes snapshot and command methods to React Native.

The React Native UI calls this through `src/tape/client.ts`.

iOS uses generated UniFFI Swift bindings and a Rust static XCFramework. The
app bridge and background URLSession downloader work through native modules;
the iOS player uses AVQueuePlayer with background audio and lock-screen controls.

#### iOS build (Apple Silicon Mac)

Install Xcode, CocoaPods, Bun and Rust, then:

```sh
export PATH=/opt/homebrew/bin:$HOME/.cargo/bin:$PATH
rustup target add aarch64-apple-ios aarch64-apple-ios-sim
# From apps/mobile:
bun install
npx expo prebuild --platform ios --no-install
(cd ios && pod install)
npx expo run:ios --configuration Release --device "iPhone 17" --no-bundler
# If Expo's final Simulator opening fails due to macOS automation permissions:
xcrun simctl launch booted com.timo-obrecht.tape
```

Pod installation builds both Rust release slices and generates Swift with the
workspace's version-pinned bindgen. Xcode refreshes these before compilation.
Outputs live in ignored `native/ios/build`; do not commit them. Changes to Rust
or its interface are picked up by the next build. Only arm64 simulators and
arm64 devices are included. First builds compile all Rust dependencies.

The generated Info.plist declares local network access and `_tape._tcp` Bonjour
services. Rust discovers members through the system's Bonjour, which needs only
those two keys and no multicast entitlement (ADR 0004, section 6).
The first launch asks for local network access; if it was denied, the logs say
`local network access denied`, and Settings → Privacy & Security → Local Network
turns it back on (discovery retries every 5 seconds). From a Mac on the same Wi-Fi, `dns-sd -B _tape._tcp` lists
the phone once a library is open, and `dns-sd -L <instance> _tape._tcp`
resolves it to the port in the app's log line `listening for other devices on
port …`.
Downloads live under Application Support with backup exclusion on the files
directory. The downloader uses one Live Activity for aggregate progress, with one optional
completion notification if Live Activities are unavailable.

#### Android startup path

The Android app starts the Rust app lazily from the Expo native module, not from React
Native filesystem APIs:

1. React Native calls a method on `tape-mobile-bridge` through `src/tape/client.ts`.
2. `TapeMobileBridgeModule.ensureOpen()` runs in Kotlin before the native command.
3. Kotlin resolves Android app-private paths:
   - database: `<context.filesDir>/tape/tape.db`
   - blobs/media: `<context.filesDir>/tape/files`
   - artwork/cache root: `<context.cacheDir>/tape`
4. Kotlin calls generated `nativeOpen(machineId, deviceName, dbPath, filesPath, cachePath)`.
5. `tape-mobile` in `native/` opens `TapeApp` with `TapeAppServices`, including the
   mobile storage service and player factory, and stores the bridge in a process slot.

Platform code lives with its feature, beside the Rust crate (ADR 0002, rule 9).
The bridge Gradle task builds Rust into one shared library, always with
`--release` (as on iOS), whatever the app's variant: a phone runs Rust as it
will in production. Set
`-PreactNativeArchitectures=arm64-v8a` to build only the connected phone's ABI.
React Native 0.88 includes foojay 1.0.0, so no Bun patch is needed.
Prebuild selects Gradle 9.4.1; there is no custom wrapper override.
Use JDK 21 and the installed Android NDK when building.

#### Lesson kept from the removed database bootstrap

If copying a catalog database between devices comes back: on Android, copy
the rows inside the destination SQLite connection (`ATTACH DATABASE ... AS
incoming_catalog`, then `INSERT ... SELECT` in one transaction). Copying rows
through Rust across two libsql connections failed with `SQLite failure: disk
I/O error` on device, although both files were valid. Export the source with
`PRAGMA wal_checkpoint(TRUNCATE)` first so the file does not depend on WAL
sidecar state, and keep the files under `filesDir`, not `cacheDir`.

---

## Relationship to Desktop Crates

The mobile app bridges into these Rust crates from the workspace:

| Crate | Role | Status |
|-------|------|--------|
| `tape-mobile` | Mobile Rust entry point, assembly, DTOs and UniFFI exports | Linked on Android and iOS |
| `tape-app` | TapeApp, commands, subscriptions, view models | Linked on Android and iOS |
| `tape-core` | Shared types (DeviceId, TrackId, etc.) | Linked through Rust bridge |
| `tape-catalog` | Business logic, operations journal, materialized state | Linked through Rust bridge |

`native/` produces an `rlib`, an Android `cdylib` (`libtape_mobile.so`) and an
iOS `staticlib`. Kotlin and Swift call it through generated UniFFI bindings.

The Rust-backed app bridge exposes playback, downloads and local file removal,
tagging, and library joining and leaving. Library snapshots include devices and
their sync status. The network module supplies the multicast lock independently
of JavaScript listeners.

---

## Development Notes

- **Java 21 required** for Android builds (Java 25 is too new for Gradle)
- **Expo SDK 58** / React Native 0.88.1 / React 19.3.0
- **New Architecture enabled** by the SDK default
- **Cannot use Expo Go** once native modules are added — must use dev client (`npx expo run:android`)
- Build artifacts: `android/app/build/outputs/apk/debug/app-debug.apk`

## Skills

See `.agents/skills/` for detailed guides on:
- `building-native-ui/` — animations, tabs, headers, visual effects, etc.
- `expo-dev-client/` — building and distributing dev clients
- `expo-module/` — creating Expo native modules (the pattern used for tape-discovery)

### SDK 58 upgrade

Dependencies follow `expo install --fix`, including TypeScript 6 and the SDK 58
native packages. Themes come from `expo-router`; the tabs' initial route is
in `unstable_settings`. The native modules are Bun links, so Expo autolinking
and JavaScript resolve the same crate folders. TypeScript preserves those
links when resolving the modules' Expo imports. Metro watches `crates/`.

The Swift modules target iOS 16.4 or later. iOS builds need Xcode on macOS
and are not checked by the Android build. Prebuild generates the SDK's scene
lifecycle when an iOS project is generated; no custom AppDelegate is kept here.
Consumer ProGuard rules preserve the Kotlin entry points called by Rust when
SDK 58's default release shrinking is enabled.

Upgrade references: [Expo's upgrade skill](https://raw.githubusercontent.com/expo/skills/main/plugins/expo/skills/expo-upgrade/SKILL.md),
[module skill](https://raw.githubusercontent.com/expo/skills/main/plugins/expo/skills/expo-module/SKILL.md),
and [SDK 58 Router migration](https://docs.expo.dev/router/migrate/sdk-57-to-58/).

### Join, download and play on Android

1. On the desktop, open the library, open its library information, and choose
   **Add a device**. Keep that invitation open and both devices on the same
   LAN/Wi-Fi (not an isolated guest network).
2. On the phone's setup screen, type that code and tap **Join library**.
   Joining dispatches `OnboardingCommand::JoinLibrary { code }`. Errors come from
   `setup.status.lastError`; the phone enters the library after joining. While
   it works, the screen shows `setup.activity` (pairing, syncing, opening).
   **Settings** opens from the gear at Home's top-right and is a screen
   over the tabs, not a tab. **Settings → Library** lists devices and their sync status. **Leave library**
   returns the app to setup.
3. **Home** is the first tab. It shows rows of cards: recently played (albums,
   artists and tags), recently imported albums, albums not played in a while,
   and the tags last updated. A card's play button plays the album, artist or
   tag (`PlaybackCommand::PlayTag` for a tag) if some of it is on the phone;
   a tap opens the album or artist page over the tab, or, for a tag, the
   Library tab on that tag's listing. The tab sends `ShowHome` while it is
   shown and `HideHome` when it is not.
4. **Library** has **Songs / Albums / Artists** below the Play and
   Shuffle bar, which sits under the screen's header and a heading on every
   view of tracks (the Library, a tag selection, an album or artist page). The
   Library's heading is in the style of an album page, centered: with one tag
   selected, the tag's picture (60% of the screen's width), its description
   (four lines, then **more**), its counts and its download button (with
   **Kept** when the phone downloads it by itself); for All music, Untagged or
   several tags, only the counts. Its height depends on that, so it is
   measured (`CollapsingCatalog.tsx`) and the lists, the rail and the scroll
   memory take it as their top. The header names what the tab shows
   (**All music**, the selected tags, or the album or artist open), at the
   place of the other tabs' titles. Tap a tab or swipe the catalog horizontally
   to switch (the pager is a native paging `ScrollView`).
   The player remains accessible. Vertical scrolling stays inside each list.
   The heading and the tab row are over the lists, and let touches through to
   the list under them (`pointerEvents`, the lists' `TopInset` spacer being
   exactly there): a swipe on the picture, the description, the counts or the
   gaps scrolls the list natively, with its momentum and bounce, as on an
   album page. Only the controls take a touch (Play and Shuffle, the download
   button, **more**, the tabs), and a swipe that starts on one does not scroll.
5. The Library's title is a menu (a small chevron follows it): it opens the
   **Show** sheet, the tag selection as on desktop, a grid of tiles as big as
   the albums' (`albumGrid.ts` has their size): **All music** (no selection),
   every tag (its picture or a tag glyph, its song count, "Kept" when it is
   kept on this phone), **Untagged** (the songs without a tag, the core's
   selection of no tag) and **New tag**. A tap on a tile shows it alone, at
   once (`setSelectedTags`), and closes the sheet; what is shown already only
   closes it. The check in the corner of a tag's picture is the desktop's
   point indicator: it adds the tag to the selection or removes it (the songs
   with all the checked tags), and the sheet stays open over the Library that
   follows; the checks show and compose at once, before the core answers
   (`tagSelection.ts`: requests go one at a time, only the latest is sent
   after one, and what was asked for is kept until the core shows it, or
   gives up with the core's error). A
   selection that loses all its tags (the last one is deleted, here or by a
   sync) is All music, and **Untagged** only what was chosen as such. A long
   press on a tag turns the sheet to its actions, and **New tag** to a name
   (pages of the sheet: a modal is never opened over a modal).
   With a selection, a back arrow
   before the title returns to All music, as the desktop's does, and the
   header names the selection (**Untagged** for none); on Android the system's
   Back does the same. Home's tag cards open the Library on that tag. The tab
   follows the listing the core shows for a new selection; a tab you picked
   holds for that selection only, and an album or artist page is not a tab.
   A new selection is a transition (`SelectionTransition.tsx`): the heading,
   tabs and list fade out in 120 ms, and the new ones fade in (220 ms, with a
   rise of 8 px) once the new heading is measured and its first rows are
   there, so that they are never laid out for the old heading (nor shown
   with the old selection's rows: the library patch carries the tags its
   listing was read under, `listingTags`); the header's title crossfades. A selection whose listing does not come in 3 seconds
   shows its error with **Try again** and **Show all music**, not a blank. Sorting, filtering and tabs are not transitions. With
   reduced motion the fades are short and nothing moves.
6. Each catalog listing shows its full count, duration and downloaded size.
   Play and Shuffle queue local files across the full selection, including
   rows not loaded on screen. Long-press a track, album, artist or tag for file
   actions. The download progress button shows in the header while downloads
   are active. The sort and filter button, at the right of the header, sorts
   the listing and, under **Show**, lists **Only on this phone** (a dot on the
   button while it is on). A
   tag's long-press actions can **Keep on this phone** (marked "Kept" in the
   Show sheet): the core downloads its tracks automatically. Settings →
   Downloads has a **Whole library** switch (every track is kept, and the tags'
   switches hide), the tags with a switch each, and the free space to leave
   (1 to 20 GB); a note shows when automatic downloads stopped at that margin.
   The same sheets manage tags (`Sheet.tsx`, `TagSheets.tsx`). A track offers
   **Tags…** to toggle its tags or create one, and an album offers **Add to
   tag…** in its sheet and on its page. A tag offers **Rename…**, **Edit
   description…** and **Delete tag…**. The Show sheet ends with **New tag**.
   With one tag selected, the Songs sort menu offers **Order** (the tag's own
   order) and each track's sheet offers **Move up** / **Move down** past its
   loaded neighbour.
7. The bottom player's Previous / Play-Pause / Next controls remain available
   while browsing tags or switching catalog tabs. A tap on it opens **Now
   playing** over the tabs: the artwork, a seek bar and the transport. Its
   tracklist button opens the **Tracklist** as a second page: history, the
   current track, Next up and the queue. A long-press on a row offers **Move
   up** and **Move down** (and **Remove from queue** for a queued track);
   **Clear** and **Clear queue** empty the sections, and **Current** scrolls
   back to the playing track. A down button, the back
   button or a swipe down closes it. Playback never streams or downloads.
8. **Settings → Listening** shows the listening statistics, read once per
   period and offset (`TapeApp::listening_stats`, no published view): totals,
   listening time per day or month, top artists, albums and tracks, and the
   devices. Week, Month, Year and All time choose the period, and the
   previous and next buttons move between periods.

The tracklist is persisted. Starting a new selection asks for
confirmation when tracks remain queued; cancelling leaves playback untouched.
Android downloads use WorkManager and may continue after the app closes;
force-stop and system scheduling restrictions still apply.

The canonical SVG icons live in the workspace's `assets/icons/`. Desktop
loads them as masks; mobile's Metro transformer bundles their source and
`SharedIcon` renders them with `react-native-svg`, applying the desired tint.

**Search** sends the typed text to the app's search palette command (the
desktop's `CatalogCommand::SearchPalette`) and shows the snapshot's `search` answer only
when its `query` is the text typed now. Artists, albums and tracks show 5
results each, with "Show N more". An artist or album opens its page; a
track opens the page of its album (also the album-less group), with that track highlighted. Pages use the shared
catalog view, so leaving the page or the tab brings back the listing the
Library tab showed. Pages play only downloaded tracks and offer download
for the others.

The setup and home DTOs include app status; the downloads DTO carries the
remaining and done counts, the failures and the last message so errors are
visible.

### Standalone release and UniFFI check

Use system JDK 21 (`JAVA_HOME=/usr/lib/jvm/java-21-openjdk-amd64`) and the
Android SDK, then run from `apps/mobile/android`:

```sh
./gradlew assembleRelease -PreactNativeArchitectures=arm64-v8a --max-workers=2 \
  '-Dorg.gradle.jvmargs=-Xmx2048m -XX:MaxMetaspaceSize=1024m'
./gradlew --stop
```

The metaspace limit avoids release R8 exhausting the SDK template's 512 MiB
limit while keeping the heap bounded. The template signs this test release
with the debug key. Its embedded JS
bundle needs no Metro server. Output: `app/build/outputs/apk/release/app-release.apk`.
If USB and Wi-Fi adb both list the S9, set `ANDROID_SERIAL` explicitly before
installing or testing.

Every bridge build runs `:tape-mobile-bridge:generateUniffiBindings` after Rust
builds. The workspace generator reads the unstripped Cargo library in library
mode and writes Kotlin to the Gradle build directory. Each module compiles its
own package. UniFFI checks contracts and checksums at load time; JNA and
generated classes have consumer R8 rules for minified releases.
