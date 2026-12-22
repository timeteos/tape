# tape-mobile

The mobile app's Rust entry point, alongside its Expo bindings. Like
`apps/desktop`, it opens `TapeApp` with platform services. It maps JavaScript
commands to app commands and app views to DTOs; feature code belongs in the
feature crates ([ADR 0002](../../../docs/decisions/0002-crate-layout.md), rule 9).

Cargo builds `tape-mobile` as an rlib, a cdylib (`libtape_mobile.so` on Android),
and an iOS static library. The JS package stays `tape-mobile-bridge`, the Expo module stays
`TapeMobileBridge`, and the Kotlin/Swift class names stay stable. The mobile app
links this package with `link:./native`; no package under `crates/` depends on it.

iOS uses `ios/build-rust.sh`, run during pod installation (before CocoaPods
enumerates generated sources) and again before Xcode compilation. It builds
release static libraries for `aarch64-apple-ios` and `aarch64-apple-ios-sim`,
generates Swift in library mode from that archive with the workspace generator,
and packages the slices as `ios/build/TapeRust.xcframework`. Cargo caches builds;
Swift and archives are always regenerated together, avoiding checksum drift.
All generated output is ignored; downloader, player and rendezvous bindings are copied into
each feature's `ios/build/generated` for CocoaPods source discovery. Intel simulators
are not supported by this script.

The Swift module lazily opens Rust using Application Support for the database
and files and Caches for artwork. Downloaded files are excluded from iCloud
backup. Snapshot events use the generated foreign observer, and Rust failure
reasons become Expo exceptions. The downloader feature pod installs a background
URLSession host, the player pod an AVQueuePlayer host and the rendezvous pod
the direct connections; all are installed before Rust opens the app. `No player on this platform yet` is only what the
player factory reports on targets other than Android and iOS.

The Android Gradle task resolves the workspace four levels above `android/`,
tracks Rust inputs in this folder and `crates/`, and builds the ABIs selected by
`reactNativeArchitectures`. `generateUniffiBindings` then runs the workspace
`tape-uniffi-bindgen` (UniFFI 0.32.0) in library mode on the unstripped Cargo
output. The generated Kotlin lives in the bridge's Gradle build directory.
The bridge, player, downloader and rendezvous compile their own generated package, each
depending on that generation task. JNA 5.19.1 is packaged as an AAR; consumer
rules retain JNA and generated classes with release R8 enabled.
The player, downloader and rendezvous install their own hosts before Rust opens the app.

`src/mobile.rs` exports the app commands and JSON snapshots. Kotlin implements
the `SnapshotObserver` foreign trait for change notifications; the Expo event
carries full snapshots and JSON patches to JavaScript. Foreign callback exceptions
become Rust errors rather than unwinding across the boundary.

`setForeground(foreground)` (React Native's `AppState`, in `app/_layout.tsx`)
tells Rust whether the app is on screen: a phone listens and announces itself
only then ([ADR 0004](../../../docs/decisions/0004-network-and-pairing.md), section 5).

The Library browse, sort, filter and paging commands cross Kotlin and Swift
through `dispatchLibrary(command)`, and versioned playback/tracklist commands
cross through `dispatchPlayback(command)` ([ADR 0015](../../../docs/decisions/0015-state-versioned-commands.md)).
Snapshots publish branded opaque version tokens (`library.version: CatalogVersion`,
`tracklist.version: TracklistVersion`, `player.version: PlayerVersion`) so
TypeScript cannot fabricate a token or mix state domains, and `tape-app` drops
any command whose version no longer matches the active state.

Rust defines the command payloads. To regenerate the checked-in TypeScript
types, run this from the workspace root:

```sh
TAPE_GENERATE_MOBILE_TYPES=1 cargo test -p tape-mobile mobile_command_types_are_current
```

From the workspace root:

```sh
cargo test -p tape-mobile
cargo clippy -p tape-mobile --all-targets -- -D warnings
cargo test -p tape-mobile -p tape-player -p tape-downloader -p tape-rendezvous --features tape-mobile/uniffi
```

See [the mobile README](../README.md) for prebuild, Android builds and device setup.

Android and iOS bindings use opt-in UniFFI 0.32 procedural macros.

Playback uses `playTrack(trackId)` for a row click (canonical order starting at that track),
and `playView(version, random)` (via `dispatchPlayback`) for Play/Random buttons. The bridge
maps `playView` to `Play { version, order }`; `tape-app` verifies `CatalogVersion` and captures
the source from its own state before queueing playback work. Neither JavaScript nor the bridge
reconstructs a playback list from the visible rows.

Playback replacement prompts arrive as `tracklist.replacement` (a string request ID).
The JavaScript client shows a Cancel / Erase and play alert and answers through
`confirmTracklistReplacement`. Rust consumes the pending captured request; the UI does
not reconstruct its source. Cancelling or answering an obsolete request erases nothing.

`setAutoDownloadLibrary(keep)` and `setAutoDownloadTag(tagId, keep)` update
automatic downloads for the open library on this device. The snapshot and
observer patches carry `autoDownloadLibrary`, `tags` and `autoDownloadMarginBytes`.
`setTheme("system" | "light" | "dark")` sets the device's theme, the desktop's
setting; the snapshot and patches carry it as `theme`.
