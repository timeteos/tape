# tape-downloader

The platform's downloader, behind one trait. See [ADR 0005](../../../docs/decisions/0005-downloads.md), section 2.

`Downloader` hands over ticket URLs, destinations and expected sizes; `Finished`
or `Failed` goes to its event channel. It does not pick peers, retry, or check
hashes: `tape-transfer` does. Only files settled as present may be played.

`platform()` selects `android::AndroidDownloader` on Android and the Rust HTTPS
client on desktop (also the temporary foreground fallback on iOS). The desktop
client runs three files at a time and dies with the process.

The Android Expo package and Kotlin code live alongside the Rust crate.
`TapeDownloaderHost.install(context)` runs before the bridge opens the Rust app.
WorkManager keeps one connected-network job per blob (`KEEP`), including across
process restarts. Each foreground worker uses HTTPS/HTTP 1.1, accepts self-signed
certificates for its own client only, refuses redirects, streams directly to the
destination and deletes failed files. It never writes beyond the expected size.
A `dataSync` foreground service and progress notification cover long batches;
bytes go to WorkManager, and Rust `progress()` returns `None`. The manifest carries
foreground service, data sync and notification permissions.

JNI submissions post to a control executor; they do not wait on the main thread.
`active()` and `cancel()` must run off the main thread. Cancellation waits for IO
to stop and for the file to be removed, and sends `Failed` before returning.
Terminal WorkManager outcomes are replayed when Rust attaches and acknowledged
on disk by work UUID before a new attempt can start. A crash during delivery can
repeat an outcome; transfer settlement uses the file as its truth. Completed work
is pruned when no other feature has retained terminal outcomes. Dropping the Rust
adapter detaches events without cancelling persisted jobs.

Android remains subject to OS job quotas, foreground data-sync limits and force
stop. Downloads restart from scratch after a failure; certificate pinning and the
iOS background implementation are still pending.

Tests:

- `tests/desktop.rs`: real ticket routes, download, oversized file, bad ticket,
  unreachable peer and cancellation.
- `src/android_wire.rs`: JSON jobs/ids, escaped paths, large sizes, invalid ids.
- `android/src/test`: exact-size copy, bounds, cancellation and progress.
- `android/src/androidTest`: real WorkManager with a self-signed HTTPS server,
  size errors, cancellation before and during IO, duplicate submit, active jobs,
  retry of a cancelled blob, and success/failure replay after host recreation.
- The mobile entry point's `checkJniExports` Gradle task scans this module's Kotlin externals
  as well as the player and bridge, checking the sole `libtape_mobile.so`.

From `apps/mobile/android` (set the installed JDK 21, SDK and phone serial):

```sh
./gradlew :tape-downloader:testDebugUnitTest :tape-downloader:connectedDebugAndroidTest -PreactNativeArchitectures=arm64-v8a
```
