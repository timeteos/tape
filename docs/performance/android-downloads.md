# Android download investigation — 2026-11-10

## Result

Tested on the connected Samsung Galaxy S9 (SM-G960F), Android 10 / API 29,
against the running desktop Tape release application on the same LAN.
The phone reported a 5 GHz Wi-Fi link rate of 468 Mbit/s. A link rate is
not an application throughput guarantee.

The network was already fast: the phone's `wlan0` receive counter increased
by 1,924,175,763 bytes over 45.38 seconds during library download, averaging
42.40 MB/s (339.2 Mbit/s). This counter is interface-wide, includes protocol
overhead and unrelated traffic, and is not a measurement of verified audio.

The bottleneck was file verification. Android's Gradle bridge then built Rust
with Cargo's dev profile, even for a release APK (it now uses `--release`). BLAKE3's portable Rust code
was unoptimized. The single transfer engine verifies completed files
sequentially; startup reconciliation also waits for verification before
processing commands. Bytes arrived much faster than files became ready.

## Controlled phone benchmark

The same native executable hashes a 32 MiB in-memory buffer three times using
`blake3::Hasher::update_reader`, the operation used by `BlobId::is_content_of`.
Only BLAKE3's dev-package optimization changes; the executable stays in dev.

| BLAKE3 setting | Runs, MB/s | Mean |
| --- | --- | --- |
| Default dev, opt-level 0 | 5.84, 5.85, 5.74 | 5.81 |
| Dev package opt-level 3 | 432.94, 436.18, 434.30 | 434.47 |

All six hashes matched. This is a roughly 74.8× CPU microbenchmark improvement,
not a 74.8× network or whole-library speedup. Both measurements ran on the
same phone; thermal state and concurrent app work were not controlled.

## Fix and real-app validation

`Cargo.toml` now sets `[profile.dev.package.blake3] opt-level = 3`.
The other dev crates retained their existing settings then (more packages
have since been added to `Cargo.toml`). Release Cargo profiles were already
optimized; when this was measured the Android release APK embedded dev Rust.
The bridge now builds with `cargo build --release`
(`apps/mobile/native/android/build.gradle`).
No download concurrency, HTTP, buffering, retries or integrity rules changed.

Installed the resulting release APK with `adb install -r`, preserving app data.
On startup, the app verified and finalized 366 remaining files totalling
8,370,041,745 bytes in 44,824 ms. Logged hash time totalled 30,123 ms
(277.86 MB/s across actual files); storage finalization totalled 14,272 ms.
These are elapsed timings, including scheduling and storage contention.
This was an interrupted library's backlog, not a replay of the same complete
album before/after; the old app's startup was interrupted to install the fix.

A new whole-library download request then returned **Nothing to download**.
Thus all library files were present after reconciliation. The experiment
adds downloaded files to the user's phone; it does not clear app data or
remove existing downloaded tracks to manufacture a repeatable benchmark.

Validation:

- 35 Rust tests passed for `tape-transfer` and `tape-downloader` with UniFFI.
- 9 Android unit tests passed (exact-copy and progress).
- 12 Android instrumented downloader tests passed on the S9, covering real
  HTTPS, sizes, cancellation, duplicates and persisted-outcome replay.
- Optimized Android release APK built and installed successfully.
- `git diff --check` passed.

## Additional issue observed, not changed here

The initial large batch produced `ConnectivityManager.TooManyRequestsException`
and WorkManager stop reason 7 (connectivity constraint). WorkManager 2.12's
source uses individual callbacks on API 28–29, whereas API 30+ shares one.
The download executor limits file IO to three copies, but not WorkManager's
greedy scheduling or foreground-worker network tracking. Many pending jobs can
therefore exhaust callback registrations and be rescheduled despite healthy
Wi-Fi. The measured network remained fast, and the library eventually completed.

A separate fix should bound *scheduled/foreground workers* while preserving a
persistent pending queue and independent cancellation. Merely enlarging the IO
pool does not fix this. Disabling WorkManager's greedy scheduler on API 28–29
is an experiment worth testing, but its API is experimental and this change
has not been shipped. Changing WorkManager versions also needs care because
2.12 uses a newer persisted database schema. No dependency downgrade was made.

## Diagnostics and artifacts

Added per-file network/queue timings under logcat tag `TapeDownloadPerf`
(Kotlin). The Rust hash/finalization/startup timings go through the shared
`log` backend: logcat tag `tape` at debug level, so a dev build (whose
default level is debug) shows them and a release build (default info) does
not. URLs and ticket tokens are not logged by this instrumentation. Rust
stderr is discarded by Android app processes, so the backend uses Android's
native log API there.

Local, ignored artifacts are in `target/download-audit/`: `summary.json`,
`network-baseline.json`, `hashbench-before.txt`, `hashbench-after.txt`,
`transfer-timings.log`, `workmanager-baseline-errors.log`, build/test logs,
`tape-optimized.apk`, and the standalone benchmark source/manifest.
The original network sample was transcribed from captured command output;
a later idle sample reused the temporary filename.

Useful commands (from the repository root):

```sh
cargo test -p tape-transfer -p tape-downloader --features tape-downloader/uniffi
adb -s 21419d90c60c7ece logcat -s TapeDownloadPerf:I tape:D
```

The device was reachable through `/home/timothee/Android/Sdk/platform-tools/adb`,
which was not on the shell PATH. USB was selected explicitly because the same
phone also appeared through Wi-Fi ADB. Stay-awake on USB was enabled for the run.
