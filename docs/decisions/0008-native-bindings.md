# 0008. Native bindings: UniFFI between Rust and Kotlin or Swift

- Status: Accepted, not implemented. Android first (a phone is at hand and
  the app runs there), then iOS on the same Rust code
- Date: 2026-11-05

## Context

Three boundaries join Rust to the platform's code on mobile:

- **The app** (`apps/mobile/native`): the Expo module calls the Rust app
  (open a library, join, play, download, observe the snapshot).
- **The player** (`crates/media/player`, [0007](0007-playback.md)): Rust
  drives Media3 (windows, play, pause, seek), Media3 reports back (started,
  ended, failed, the system's commands, interruptions).
- **The downloader** (`crates/net/downloader`, [0005](0005-downloads.md)):
  Rust submits jobs to WorkManager, WorkManager reports outcomes.

All three are hand-written JNI: every function is named twice (a
`Java_…` symbol in Rust, an `external fun` in Kotlin), events and
operations are numeric constants mirrored in both languages, and data
crosses as JSON (`android_wire.rs`). Nothing but a Gradle task listing
the exported symbols checks that both sides agree; a mismatch is found at
run time, on the phone. iOS has none of it, and would need a second
hand-written layer in C.

## Decision

1. **UniFFI** (0.32, procedural macros, no UDL file) generates every
   binding between Rust and Kotlin, and later Swift. No hand-written JNI,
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
   (`#[uniffi::export(with_foreign)]`): `PlayerHost`, `DownloaderHost`.
   Kotlin implements it (Swift later) and installs it once at startup. The
   Rust side (`NativePlayer`, `NativeDownloader`) is the same for both
   platforms.
5. **Calls from the platform are exported functions** taking typed records
   and enums (a window, an event, a job, an outcome). JSON, numeric
   constants and the export checker go away: UniFFI checks at load that the
   bindings match the library (API checksums) and fails loudly if not.
6. **Bindings are generated, never committed**: at build time, from the
   built library ("library mode"), into the build directory. Each crate
   names its Kotlin package in its `uniffi.toml`. The generator is a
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

- **Keep hand-written JNI**: what exists. Each change is written four times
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
- `src/android.rs`, `src/android_wire.rs` and the JNI constants
  (`JniProtocol`) are deleted in the player and the downloader; the app's
  `src/android.rs` becomes exported functions. The `jni` crate leaves the
  workspace.
- Once implemented, 0002, 0005 and 0007 describe the bindings as they are
  (file names, the hosts' installation), and this record's status says so.
- Tests: the Rust tests of the player, downloader and app are unchanged;
  the conversion tests of `android_wire.rs` become tests of the records'
  conversions; the Kotlin instrumented tests keep passing on a phone; and a
  manual run on the phone checks joining, downloading, playing and the
  notification's controls.
