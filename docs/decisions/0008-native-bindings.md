# 0008. Native bindings: UniFFI between Rust and Kotlin or Swift

- Status: Accepted; implemented for Android and iOS (app bridge, player host,
  background downloader); notification host on Android
- Date: 2026-11-05

## Context

Four boundaries join Rust to the platform's code on mobile:

- **The app** (`apps/mobile/native`): the Expo module calls the Rust app
  (open a library, join, play, download, observe the snapshot).
- **The player** (`crates/media/player`, [0007](0007-playback.md)): Rust
  drives Media3 (windows, play, pause, seek), Media3 reports back (started,
  ended, failed, the system's commands, interruptions).
- **The downloader** (`crates/net/downloader`, [0005](0005-downloads.md)):
  Rust submits jobs to WorkManager, WorkManager reports outcomes.
- **Notifications** (`crates/platform/notifications`): on Android, Rust asks
  the host to show or dismiss a notification and for the permission, and the
  host reports the permission's answer.

All four use UniFFI procedural macros. Each feature owns its typed interface
and platform host. The app links their scaffolding into one library; generated
Kotlin and Swift bindings check API checksums when loaded.

## Decision

1. **UniFFI** (0.32, procedural macros, no UDL file) generates every
   binding between Rust and Kotlin or Swift. No hand-written JNI,
   no hand-written C ABI.
2. **One native library per app**, `tape-mobile`, which links the crates.
   Each crate declares its own interface (`uniffi::setup_scaffolding!()`)
   behind a `uniffi` cargo feature that `tape-mobile` enables; desktop
   builds do not compile UniFFI.
3. **The interface stays with its feature** ([0002](0002-crate-layout.md),
   rule 9): it is in the crate, in `src/mobile.rs`, shared by Android and
   iOS. The Kotlin and Swift that implement it stay in the crate's
   `android/` and `ios/` folders.
4. **Calls into the platform go through a foreign trait**
   (`#[uniffi::export(with_foreign)]`): `PlayerHost`, `DownloaderHost`,
   `NotificationHost`. Kotlin implements all three; Swift implements the
   player and the downloader (iOS notifications use the Apple backend in Rust,
   with no host). Hosts are installed once at startup. The
   Rust side (`NativePlayer`, `NativeDownloader`) is the same for both
   platforms.
5. **Calls from the platform are exported functions** taking typed records
   and enums (a window, an event, a job, an outcome). Hand-written transport
   encodings and the export checker are absent: UniFFI checks at load that the
   bindings match the library (API checksums) and fails loudly if not.
6. **Bindings are generated, never committed**: at build time, from the
   built library ("library mode"), into the build directory. Each crate
   names its Kotlin package and Swift modules in its `uniffi.toml`. The generator is a
   binary of the workspace, so its version is the library's.
7. **Only the transport changes.** What each boundary means stays as
   decided in 0005 and 0007: `Player` methods do not block, events keep
   their order, a player is a token, WorkManager jobs are persisted and
   acknowledged, a failing host closes the player or synthesizes the
   downloads' failures.
8. **JavaScript is out of scope.** The Expo modules keep calling Rust
   through Kotlin (now the generated bindings), and snapshots stay JSON
   towards JavaScript. Replacing that by JSI is a later decision;
   `uniffi-bindgen-react-native` would be the candidate, from the same
   annotations.

## Alternatives

- **Keep hand-written JNI**: the previous transport. Each change was written four times
  (Rust, Kotlin, the constants, the JSON), and iOS doubles that.
- **A C ABI with cbindgen**: generates the C header only; Kotlin still
  needs JNI by hand and Swift a wrapper by hand.
- **`uniffi-bindgen-react-native` for everything**: it binds Rust to
  JavaScript. The player and the downloader are called by the platform
  (Media3, WorkManager), without JavaScript; they need Kotlin and Swift
  bindings anyway.

## Consequences

- Kotlin bindings use JNA: the app depends on `net.java.dev.jna:jna`
  (`@aar`), and release builds keep JNA and the generated classes from R8.
- A Rust panic inside an exported function becomes a Kotlin exception; a
  Kotlin exception inside a host method becomes an error on the Rust side,
  handled as a failed host (as today).
- Feature interfaces live in `src/mobile.rs`, gated by the opt-in `uniffi`
  feature. The app's Gradle build enables that feature explicitly.
- `generateUniffiBindings` depends on `buildRustBridge`, reads the unstripped
  library in the Cargo target directory and runs the workspace's version-pinned
  `tape-uniffi-bindgen`. Each Android module compiles only its generated
  Kotlin package from the bridge's build directory; no generated source is committed.
- Every foreign method returns a result. Each error type converts
  `UnexpectedUniFFICallbackError`, so unexpected Kotlin exceptions follow
  the same host-failure path as declared errors.
- On iOS, pod installation generates Swift and a device/Apple Silicon simulator
  XCFramework from release static libraries. An Xcode phase refreshes them before
  compilation; Cargo reuses unchanged outputs. Generated files stay under the
  ignored bridge `ios/build` directory, with a generated copy in the downloader's
  and in the player's `ios/build/generated`. The downloader compiles its own Swift
  package in its feature pod; the bridge owns the single Rust archive.
- No workspace crate directly depends on `jni`. Cargo.lock still includes it
  for CPAL's optional Android backend; the mobile app does not link that backend.
- Tests cover record conversions, existing playback and download behavior,
  Kotlin unit tests and phone instrumentation. Release installation checks
  binding contracts and JNA loading; join/download/playback receive manual testing.
