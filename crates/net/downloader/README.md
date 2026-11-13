# tape-downloader

The platform's downloader, behind one trait. See [ADR 0005](../../../docs/decisions/0005-downloads.md), section 2.

`Downloader` hands over ticket URLs, destinations and expected sizes; `Finished`
or `Failed` goes to its event channel. It does not pick peers, retry, or check
hashes: `tape-transfer` does. Only files settled as present may be played.

A `Failed` event carries a `Failure`: `Cancelled`, `Peer` (network, TLS, HTTP,
a wrong size), `Local` (the file cannot be created or written) or `NoSpace` (a
full disk); `tape-transfer` asks another device only after `Peer`. `progress()`
is a lossy watch of the running jobs' bytes, updated every 250 ms per job at
most, on every platform.

`platform()` selects `mobile::NativeDownloader` on Android and iOS and the Rust HTTPS
client on desktop (also Android's fallback if its host cannot attach). iOS
reports failed jobs if its background host cannot attach, without a foreground
fallback. The desktop
client runs three files at a time and dies with the process.

The Android Expo package and Kotlin code live alongside the Rust crate.
The opt-in `uniffi` feature exposes `DownloaderHost`, `DownloadJob`,
`DownloadOutcome` (with its `DownloadFailureKind`) in `src/mobile.rs`. Kotlin
installs the foreign host with `installDownloaderHost`, reports acknowledged
outcomes through `downloaderEvent` and running bytes through
`downloaderProgress`. Generated bindings live only in Gradle's build directory.
`TapeDownloaderHost.install(context)` runs before the bridge opens the Rust app.
WorkManager keeps one connected-network job per blob (`KEEP`), including across
process restarts. Each foreground worker uses HTTPS/HTTP 1.1, accepts self-signed
certificates for its own client only, refuses redirects, streams directly to the
destination and deletes failed files. It never writes beyond the expected size.
A `dataSync` foreground service and progress notification cover long batches;
workers publish their bytes to WorkManager every 250 ms at most, and while Rust
is attached a WorkManager observer passes them to `downloaderProgress`. Errors
of the destination's stream are the device's (`DeviceOutput`): `nospace` when
the errno (ENOSPC, EDQUOT) or message says so, else `local`; a cancelled work
is `cancelled`; everything else is `peer` (`DownloadFailure.kt`). The manifest
carries foreground service, data sync and notification permissions.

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
  unreachable peer, a file that cannot be written, and cancellation, each with
  its `Failure`.
- `src/mobile/tests.rs` (feature `uniffi`): typed jobs/outcomes and failure kinds,
  host progress, paths, large sizes, invalid ids.
- `android/src/test`: exact-size copy, bounds, cancellation, progress and
  failure kinds.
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
A versioned journal under Application Support contains running and terminal attempts.
The host creates a suspended task, tags it with an attempt UUID, persists its running
entry, then resumes it. A failed save cancels the suspended task and returns a per-job
failure. Every submit is recorded or explicitly rejected; a terminal attempt can be
replaced in the same journal write even while its acknowledgement save is pending.
Unreadable or old journals are logged and discarded; there is no legacy migration.

All state decisions and moves into the destination run on one serial queue.
Cancel marks the attempt terminal with Failed("cancelled"), cancels any known task,
deletes the destination, attempts persistence and delivers to Rust before returning.
Removal errors other than not-found are logged; they do not block the cancelled
outcome. Cancel never waits for URLSession callbacks or acknowledgement persistence.
Late callbacks for cancelled or unknown attempts only discard temporary files and
cannot write the destination. A failure keeps its kind in the journal entry
(`DownloadKind`; absent in older entries, meaning the peer's): a file error
(reading the downloaded file or moving it into the destination) is `nospace`
for `NSFileWriteOutOfSpaceError` or POSIX ENOSPC/EDQUOT and `local` otherwise; a URLSession error is the device's for its
file codes (`NSURLErrorCannotWriteToFile` and the like), the peer's otherwise.
`didWriteData` passes bytes to `downloaderProgress` every 250 ms per job at most. In-memory delivery occurs once when Rust accepts it,
even if saving fails; unavailable receivers and journal writes retry every second
and on host/delegate calls. Replay across process death is at least once.

After session recreation and getAllTasks, untracked tasks are cancelled. Running
entries with no task make `active() = nil` while queued callbacks get a 10-second
grace period. A real callback wins during that period; otherwise they end with
Failed("interrupted"). Each download needs HTTP 200 and an
exact size before it moves to the final destination. Blob hashes are checked by
transfer as usual. TLS trust accepts the peer's self-signed certificate for this
session only (ADR 0005); pinning is not implemented. Background sessions follow
redirects automatically; the final scheme/host/effective port/path must match
the requested URL or the job fails. Transfer's hash check guarantees content.

URLSession owns temporary files and OS scheduling. One Live Activity displays
aggregate byte progress, track counts and failures for overlapping submissions.
The Expo plugin `apps/mobile/plugins/with-download-activity.js` adds the WidgetKit
extension and Live Activity support during prebuild. The activity ends once the
batch settles; background-session completion waits for the final activity update.
If Live Activities are unavailable, one optional completion notification covers
the batch. There are no per-track notifications. Attempt identities and a durable
aggregate prevent replayed completions from creating duplicate alerts. Cancelled
jobs are counted separately from failures.

[ActivityKit updates](https://developer.apple.com/documentation/activitykit/displaying-live-data-with-live-activities)
run when iOS gives the app execution time; continuous background refresh while
the process is suspended is not guaranteed. No APNs server is used. A force-quit cancels background transfers according to iOS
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

It drives the pure state machine and its effects with controlled persistence,
task callbacks and time: immediate cancellation, stale-file discard, delivery despite
save failure, transactional submit/replacement, relaunch reconciliation and grace,
at-least-once replay, session routing and redirect validation. The host executes these
effects; the suite does not simulate real URLSession scheduling or filesystem errors.
