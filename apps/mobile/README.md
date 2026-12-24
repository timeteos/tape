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
      index.tsx           # The desktop's pages, in its order and with its icons: the library's (links), then this phone's settings, then About
      library-info.tsx    # Devices management (last synced datetime, manual sync, add/remove device) and leaving the library
      listening.tsx       # Listening statistics over 7, 30 or 365 days, or ever
      ranking.tsx         # Duels between two tracks and the tracks ranked by Elo
      storage.tsx         # Automatic downloads, then what is on this phone, to remove some of it
    now-playing.tsx       # Player over the tabs: Now playing, with the Tracklist fading in over it as its second page
    share.tsx             # Music sent to or received from a device nearby (ADR 0019): the QR code and the code, the scanner, the preview, the progress and the outcome
    setup.tsx             # Join a library with a pairing code, or create one
    (tabs)/               # Tab screens
      index.tsx           # Home
      library.tsx         # Library root: the browse menu and the tag tiles
      search.tsx          # Search root: the text and its results
  src/
    navigation/           # One page stack per tab, kept by the core (ADR 0016)
      routes.ts           # Tab, Route (album, artist, tag, listing), Entry, OpenPage: the core's types
      navigation.ts       # Reads the stacks from the snapshot (useStack); opener(stack), close, back, toRoot, setShown, showPicker, openFromPlayer send the core's commands, in order (a push with its stack's version), asking the leave guards first
      guards.ts           # The leave guards, by entry id (a tag being edited)
      PageStack.tsx       # A root and its pages as flat siblings: slide in once ready, the one under moves aside and freezes, swipe back from anywhere on the page (a track's row takes its own swipes first)
      TabStack.tsx        # A tab's root and its stack; the system's Back and the tab's button (closes the pages, else scrolls the root to its top)
      RouteScreen.tsx     # The screen of a route: CatalogPage, TagPage or ListingPage
    components/
      PlayerBar.tsx       # The player above the tab bar; a tap opens Now playing with where the bar is
      NowPlaying.tsx      # The Now playing page: cover, track, SeekBar, Transport; grows out of the bar above the tab bar and shrinks back into it
      PlayerClose.tsx     # The down button at the top of Now playing and of the Tracklist, at the same place on both
      OutputButton.tsx    # Where the sound goes, between the tags and the tracklist under the player's buttons: iOS's AirPlay picker, Android's output switcher
      SeekBar.tsx         # Seek bar of the player
      Transport.tsx       # The player's buttons, at the same place under Now playing and the Tracklist: previous, play, next; under them tags, output, tracklist
      Tracklist.tsx       # The tracklist: history, current, queue, next up; its header sets Repeat; a row's grip drags it onto another, which trade places
      CatalogPage.tsx     # Album or artist page, shared by every tab; an artist's shows its albums in a grid, each opening over it
      TagPage.tsx         # A tag's page, shared by every tab: its tracks, sort, menu and edit
      ListingPage.tsx     # The Library's Tracks, Albums or Artists as a page
      MarqueeText.tsx     # A line that never wraps nor changes size: cut with …, a tap makes it go by (Now playing's title)
      SwipeRow.tsx        # A row that slides: to the right a track's Play next / Add to queue (TrackSwipe), to the left the tracklist's Remove
      CatalogMenu.tsx     # The context menu of a track, an album, a tag or an artist, opened where the finger is; its tags and a new tag's name are pages of it; a tag's Edit opens its page in edit mode
      TagEdit.tsx         # A tag edited on its page: picture (the system's photo picker and square crop), name, description, tracks to remove and to add; saved on ✓
      MusicPicker.tsx     # Add music, over a tag being edited: the Library's Tracks, Albums, Artists, their pages and a search, in pick mode
      pick.tsx            # Pick mode: the ⊕/✓ the Library's rows show in the Add music sheet, and the marks
      scrollMemory.ts     # The scroll of a Library list: its offset for the top of the Library, kept per tag selection and sort
      Rail.tsx            # The catalog rail (ADR 0012): ticks and touch gestures
      CatalogHeading.tsx  # The Library's heading: a tag's picture, description and download button, or the counts
      CollapsingCatalog.tsx  # The measured heading and Play bar scroll away with the listing
      LibraryListing.tsx  # A Library listing under its heading, its sort and filter button; shared by the Library and Add music
      CatalogViewport.tsx, AlbumsList.tsx, ArtistsList.tsx, VirtualizedTrackList.tsx
                          # The Library's lists
      SearchResultRow.tsx # A search result's row, shared by Search and Add music
      albumGrid.ts        # The size of an album's cover in the grid, which the tag tiles share
      Downloads.tsx       # A file's and a collection's download marks (a remote player's screen while one is selected), the downloads' button and sheet
      RemoteBanner.tsx    # "Showing <desktop>'s files", 3 s over every screen once a remote player is picked
      Sheet.tsx           # The downloads sheet frame and keyboard height hook
      SharedIcon.tsx
      QrCode.tsx          # An invitation's QR code, from the core's modules
      theme.ts            # The desktop's light and dark colors and its fonts; Settings picks the theme, or the system's appearance
      Text.tsx            # Text and TextInput in IBM Plex Sans: every text of the app uses these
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
npx expo prebuild --platform ios --clean --no-install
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

Sharing uses three Swift files of `crates/net/rendezvous/ios`, which
`TapeRendezvousHost` gives Rust as its `NativeLinks` (ADR 0019, section 3):

- `ApplePeer.swift` links an Apple device to another device over their shared
  network, or to another Apple device over peer-to-peer Wi-Fi. It relays TCP
  between Rust at `127.0.0.1:42871` and a temporary `_tape-share._tcp` service,
  whose name Rust derives from the invitation code. Rust listens there on the
  host and dials it on the guest. Rust authenticates and encrypts: the relay
  does neither.
- `AndroidHotspot.swift` joins an Android device's temporary hotspot after iOS
  asks the user. It needs the Hotspot Configuration capability on the App ID,
  which `app.json` declares.
- `HotspotSignal.swift` waits for the Android device to say over Bluetooth that
  this hotspot is open. It advertises, only while the app is in the foreground.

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
   over the tabs, not a tab: a sheet at two thirds of the screen that grows
   to a page of its own, under the status bar, when scrolled or pulled up
   (`settings/_layout.tsx`); pulled down or tapped around, it goes. Its
   sections are titled groups of rows (`SettingsList.tsx`), laid out as the
   desktop's. Each tab has a stack of pages over its root (albums, artists,
   tags, Library listings; ADR 0016) that stays while another tab is shown;
   its button brings it back there, and pressed on the tab shown, brings it
   back to its root (Home, the Library's menu, Search's results). The stacks
   live in the core (`snapshot.navigation`): the app sends push, close,
   close all and show stack, and the core derives the catalog view and the
   album or artist page (`snapshot.detail`) from the stack shown. A push
   carries its stack's version (`snapshot.navigation.versions`), read when the
   user acted, and the core drops it if that stack's pages changed since (a
   second tap before the first page arrives); a close names its entry, so a
   second Back for the same page does nothing. The app sends these commands
   one after the other, so they arrive in order. A screen pushes on its own
   stack (a route screen on its tab's, the Add music sheet on `picker`); the
   player pushes on the stack shown, unless another one is shown once it has
   shrunk. **Settings → Library** lists devices and their sync status. **Leave library**
   returns the app to setup.
3. **Home** is the first tab. An empty library offers to add a
   computer, which imports music, and **Receive music**. The same action in Settings opens the QR scanner and manual code
   entry. Sharing a tag sends the local tracks in its order, its
   description and its picture.
   A populated library shows rows of cards, each scrolling sideways:
   recently played (albums, artists and tags), the tags last updated, recently
   imported albums, and albums not played in a while. A card's play button plays the album, artist or
   tag (`PlaybackCommand::PlayTag` for a tag) if some of it is on the phone;
   a tap opens the album, artist or tag page over the tab. Home reads the
   catalog's Home view from `library.data` and keeps what it last showed under
   the pages. Back closes one page at a time.
4. **Library** opens on a browse menu with **Tracks**, **Albums**, and
   **Artists**, followed by square artwork tiles for tags. Each row or tile
   opens its listing or tag page from the right. Back returns to the menu.
5. A tag page (the same in every tab) lists tracks and uses the tag's picture and description in
   its collapsible heading. The listing carries its own tag IDs
   (`listingTags`) so the screen can wait for the requested rows during
   navigation. Long-press a tag tile for actions (its **Edit** opens the page
   already editing) or use **New tag** to create one. While a tag is edited,
   swiping back is off and leaving the page asks first whether to drop the
   changes.
6. Each catalog listing shows its full count, duration and downloaded size.
   Play and Shuffle queue local files across the full selection, including
   rows not loaded on screen. Tracks, albums, tags and artists share
   their context menu (`CatalogMenu.tsx`): a tappable heading opening the
   subject's page (or a track's album) when not already on it, Play next, Add
   to queue (while there is a queue), Tags for a track or an album (checked, or
   an album added, and made in the menu), a track's Go to artist, a tag's Keep
   on this phone, Rename, Edit description and Delete, then Download or Remove
   from this phone as the files allow. A long press opens
   it anywhere one shows (Home's cards, the Library, a page, Search's
   results); an album's page and a tag's listing have it behind the "…" of
   their header, and show how much is on this phone (a pie, 4/10, the size)
   in place of a download button. An artist's menu in the Library has its
   heading, queue actions and files. An artist's page shows its albums in a grid, each opening its
   page over it. A swipe to the right goes back from an album, artist or
   listing page. The download progress button shows in the header while downloads
   are active. The sort and filter button, at the right of the header, sorts
   the listing and, under **Show**, lists **Only on this phone** (a dot on the
   button while it is on). A
   tag's menu can **Keep on this phone**: the core downloads its tracks automatically. Settings →
   Storage → Automatic downloads has a **Keep the whole library** switch (every track is kept, and
   **Keep these tags** hides), the tags with a switch each, and the free space to leave
   (1 to 20 GB); a note shows when automatic downloads stopped at that margin.
   With one tag selected, the Songs sort menu offers
   **Order** (the tag's own order).
7. The bottom player's Previous / Play-Pause / Next controls remain available
   while browsing tags or switching catalog tabs. A tap on it opens **Now
   playing** over the tabs: the artwork, a seek bar and the transport. Its
   tracklist button opens the **Tracklist** as a second page: history, the
   current track, Next up and the queue. A long-press on a non-current row
   offers **Move up**, **Move down** and **Remove from tracklist**;
   **Clear** and **Clear queue** empty the sections, and **Current** scrolls
   back to the playing track. A down button, the back
   button or a swipe down closes it. Playback never streams or downloads.
8. **Settings → Listening** shows the listening statistics, read once per
   range (`TapeApp::listening_stats`, no published view): what a listen is,
   totals, listening time per day, week or month, top artists, albums and
   tracks (by listens and by time), and the devices. 7 days, 30 days, 1 year
   and Ever choose the range; 1 year shows once listens go back further than
   30 days, Ever once they go back further than a year.
9. **Settings → Ranking** is the desktop's Ranking: opening it sends
   `showRanking` (`CatalogCommand::ShowRanking`), which draws a duel and
   publishes the 100 best-rated tracks in `snapshot.ranking`. A tap on a
   track's card prefers it and **Can't decide** is a draw (`decideDuel`); the
   core ignores a decision for a duel no longer shown, rates both tracks and
   draws the next. Each card and row shows the track's Elo rating and duels.
   A duel track on the phone can be listened to first (`previewDuelTrack`):
   the play button under its card (apart from the card, which votes), or a
   tap on its bar to play from there. The preview has
   a player of its own (`PlayerFactory::create_preview`), without the lock
   screen's controls or a media session; playback pauses and its tracklist
   stays. Leaving the page stops it (`stopDuelPreview`). The **On this
   phone** pill by the title (a device setting, `setDuelLocalOnly`) draws duels from the
   tracks whose file is here; the ranking still lists every rated track.

The tracklist is persisted. Starting a new selection asks for
confirmation when tracks remain queued; cancelling leaves playback untouched.
Android downloads use WorkManager and may continue after the app closes;
force-stop and system scheduling restrictions still apply.

The canonical SVG icons live in the workspace's `assets/icons/`. Desktop
loads them as masks; mobile's Metro transformer bundles their source and
`SharedIcon` renders them with `react-native-svg`, applying the desired tint.

**Search** sends the typed text to the app's search palette command (the
desktop's `CatalogCommand::SearchPalette`) and shows the snapshot's `search` answer only
when its `query` is the text typed now. Results appear in one score-ordered list
of artists, albums and tracks; when the input is empty, the last 10 tapped items
on this device are shown under "Recent" (with "Clear"). An artist or album opens
its page; a track opens the page of its album (also the album-less group), with
that track highlighted, and every tap records the item in local search history.
Pages open on the Search tab's stack; the player opens its pages on the tab
shown under it. An album page's artist credit opens the artist's page. Pages play only downloaded tracks and offer
download for the others.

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

## Bug reports

Error screens and alerts open **Report a bug** with the error filled in.
Settings → About Tape opens a blank report. Both use the desktop app’s
confidential issue endpoint. The report includes the app and OS versions.
Logs are optional and can be reviewed before sending. The mobile logger
keeps up to 32 KiB of recent Tape messages in memory while the process runs.
It works even if opening a library failed. Wi-Fi Direct failures include
the operation, band and Android reason code in this log.

## Direct Wi-Fi sharing

Sharing has one code and no choice of network: Tape uses the common network,
or else connects the devices directly (ADR 0019, section 3, has the table).
Android 10 or later opens a temporary access point for that, with
`DirectWifi.java` (`crates/net/rendezvous/android`). Before the first share it asks for Nearby Wi-Fi Devices
(Android 13 and later) or precise location (Android 10–12). Android 12 can
ignore a request for precise location alone, so Tape asks for approximate and
precise access together. If refused, sharing still works on a common
network, and the screen that shows the code says what is missing. When an iPhone or iPad sends to an Android device without one, the
Android device says over Bluetooth that its network is open
(`HotspotSignal.kt`), and the iPhone joins it once the user accepts iOS's
prompt. That needs Bluetooth on both, which Tape asks to use: iOS the first
time a code is shown, Android 12 and later before receiving from one. Keep both apps open
until the outcome appears.

Android does not start a share with Wi-Fi off: it asks, then opens the system's
panel (`share.ts`, `Radios.kt`). Receiving from an iPhone or iPad, which the code
tells, needs Bluetooth on too, and Location before Android 12. If the permission
for either is refused, only a common network remains.
