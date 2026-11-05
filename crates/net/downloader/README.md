# tape-downloader

The platform's downloader, behind one trait. See [ADR 0005](../../../docs/decisions/0005-downloads.md), section 2.

`Downloader` hands over ticket URLs, destinations and expected sizes; `Finished`
or `Failed` goes to its event channel. It does not pick peers, retry, or check
hashes: `tape-transfer` does. Only files settled as present may be played.

`platform()` selects `mobile::NativeDownloader` on Android and iOS and the Rust HTTPS
client on desktop (also Android's fallback if its host cannot attach). iOS
reports failed jobs if its background host cannot attach, without a foreground
fallback. The desktop
client runs three files at a time and dies with the process.

The Android Expo package and Kotlin code live alongside the Rust crate.
The opt-in `uniffi` feature exposes `DownloaderHost`, `DownloadJob` and
`DownloadOutcome` in `src/mobile.rs`. Kotlin installs the foreign host with
`installDownloaderHost` and reports acknowledged outcomes through
`downloaderEvent`. Generated bindings live only in Gradle's build directory.
`TapeDownloaderHost.install(context)` runs before the bridge opens the Rust app.
WorkManager keeps one connected-network job per blob (`KEEP`), including across
process restarts. Each foreground worker uses HTTPS/HTTP 1.1, accepts self-signed
certificates for its own client only, refuses redirects, streams directly to the
destination and deletes failed files. It never writes beyond the expected size.
A `dataSync` foreground service and progress notification cover long batches;
bytes go to WorkManager, and Rust `progress()` returns `None`. The manifest carries
foreground service, data sync and notification permissions.

UniFFI submit, attach, `active()`, `cancel()` and detach wait on their calling
background thread (never the main thread). Submit returns once WorkManager has
recorded each job; per-job recording failures, and any submit/cancel that never
reaches WorkManager, end in synthesized `Failed` events in Rust. `active()`
returns `None` (unknown) when the platform cannot be asked or a work lacks its
blob tag, and transfer then settles nothing. Cancellation waits for IO to stop
and for the file to be removed, and sends `Failed` before returning. If the
Kotlin host is not installed or cannot be attached, `platform()` logs why and
falls back to the desktop downloader (foreground only). Terminal WorkManager
outcomes are replayed when Rust attaches and acknowledged on disk by work UUID
before a new attempt can start. A crash during delivery can repeat an outcome;
transfer settlement uses the file as its truth. Completed work is pruned when
no other feature has retained terminal outcomes. Dropping the Rust adapter
detaches events without cancelling persisted jobs.

Android remains subject to OS job quotas, foreground data-sync limits and force
stop. Downloads restart from scratch after a failure; certificate pinning
is still pending. `POST_NOTIFICATIONS` is
declared but not requested at runtime, so the progress notification may not
show on Android 13+; the foreground service still runs.

Tests:

- `tests/desktop.rs`: real ticket routes, download, oversized file, bad ticket,
  unreachable peer and cancellation.
- `src/mobile.rs` (feature `uniffi`): typed jobs/outcomes, paths, large sizes, invalid ids.
- `android/src/test`: exact-size copy, bounds, cancellation and progress.
- `android/src/androidTest`: real WorkManager with a self-signed HTTPS server,
  size errors, cancellation before and during IO, duplicate submit, active jobs,
  retry of a cancelled blob, success/failure replay after host recreation,
  submit recorded before returning, and a tag-less work failing `active()`
  without blocking other jobs.
- The mobile entry point generates Kotlin bindings from the unstripped
  `libtape_mobile.so`; checksum checks enforce the contract at load time.

From `apps/mobile/android` (set the installed JDK 21, SDK and phone serial):

```sh
./gradlew :tape-downloader:testDebugUnitTest :tape-downloader:connectedDebugAndroidTest -PreactNativeArchitectures=arm64-v8a
```

### iOS

`ios/TapeDownloaderHost.swift` implements the same foreign host using a persistent
background URLSession. The app bridge installs it before opening Rust; Expo's
AppDelegate subscriber reconnects the session when iOS delivers background events.
A journal under Application Support records jobs before task resume, and outcomes
before delivery to Rust. Each attempt has a UUID in its task description. Attach
replays pending outcomes and fails accepted jobs whose task was never created.
Missing tasks that might have queued delegates remain unresolved (`active() = nil`).
Cancellation waits for final completion, failed-file removal and persisted Rust
acknowledgement; journal failures retry every second and on host/delegate calls.
Stale callbacks cannot affect a replacement attempt. Each download needs HTTP 200 and an
exact size before it moves to the final destination. Blob hashes are checked by
transfer as usual. TLS trust accepts the peer's self-signed certificate for this
session only (ADR 0005); pinning is not implemented. Background sessions follow
redirects automatically; the final scheme/host/effective port/path must match
the requested URL or the job fails. Transfer's hash check guarantees content.

URLSession owns temporary files and OS scheduling. Completion notifications are
optional, with permission requested on first submit; continuous Live Activity
progress is pending. A force-quit cancels background transfers according to iOS
policy. LAN permission support is implemented. Real-device testing must cover
suspension, relaunch, LAN permissions, TLS challenges and cancellation, and resolve
whether Rust mDNS needs Apple's multicast entitlement (not requested).
Generated Swift and headers live in ignored
`ios/build/generated`; the feature pod compiles them while the app bridge links
the single Rust XCFramework. Both use workspace UniFFI 0.32 library mode.

Run the Foundation-only attempt/journal XCTest suite on a Mac with Xcode:

```sh
swift test --package-path crates/net/downloader/ios
```

It exercises cancellation/reuse with stale callbacks, persistence and acknowledgement
failures, replay after relaunch, missing/untagged tasks, foreign-session completion
and final-response redirect validation. It does not simulate iOS background scheduling.
