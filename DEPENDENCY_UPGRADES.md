# Dependency and toolchain audit

Audited on 2026-10-31 against crates.io, the npm registry, PyPI, and upstream
release APIs. Versions below are stable releases; prereleases were excluded.

## GPUI

The newest published [`gpui`](https://crates.io/crates/gpui) is still **0.2.2**.
Updating its registry version therefore does not update the framework to recent
Zed code. The workspace now uses GPUI from
[Zed v1.26.2](https://github.com/zed-industries/zed/releases/tag/v1.26.2), pinned to
`c4273271092b0287f7d181f616bd5171e0a2f70c`. The package's own version remains
`0.2.2`; its Git source and revision identify the upgrade.

Both `gpui` and the newly required `gpui_platform` use that exact revision.
Desktop startup now calls `gpui_platform::application()`, with Wayland, X11 and
font-kit enabled. Other API migrations:

- Explicit flex grow factors preserve the existing layouts.
- Focus calls pass the application context.
- Playback refresh uses the background executor's timer.
- Scrollbar limits use `Point.y` instead of `Size.height`; maximum offsets remain
  positive and actual scroll offsets remain negative.

Upstream's platform split also brings its current WGPU renderer and pinned Git
dependencies into `Cargo.lock`. Initial fetching and compilation are substantially
larger than with the old registry package. Keep the lockfile committed and use
`--locked` for reproducible builds. On future GPUI upgrades, change **both** Git
revisions together and repeat desktop compilation and interaction checks.

[`gpui-ce` 0.3.0](https://github.com/gpui-ce/gpui-ce) is another available path,
but it is a separately maintained fork. This upgrade follows Zed upstream.

## Rust upgrades applied

The table describes direct dependencies, using the previous lockfile's resolved
versions rather than only the older minimum versions in the manifest.

| Dependency | Previous | Updated |
| --- | --- | --- |
| base64 | 0.22.1 | 0.23.1 |
| blake3 | 1.8.4 | 1.8.7 |
| clap | 4.6.0 | 4.6.7 |
| libsql | 0.9.30 | 0.10.0 |
| lofty | 0.23.3 | 0.25.5 |
| mdns-sd | 0.19.1 | 0.21.6 |
| rand | 0.10.0 | 0.10.3 |
| rodio | 0.22.2 | 0.23.0 |
| serde | 1.0.228 | 1.0.229 |
| serde_json | 1.0.149 | 1.0.154 |
| smallvec | 1.15.1 | 1.16.4 |
| tokio | 1.51.0 | 1.54.1 |
| turso | 0.6.0 | 0.8.3 |
| uuid | 1.23.0 | 1.29.0 |

`image` 0.25.10, `tempfile` 3.27.0 and `walkdir` 2.5.0 were already current.
Other compatible transitive dependencies were refreshed by `cargo update`.

The repository previously inherited whichever Rust toolchain was installed.
[`rust-toolchain.toml`](rust-toolchain.toml) now pins
[stable Rust 1.99.1](https://doc.rust-lang.org/stable/releases.html#version-1991-2026-10-15),
with rustfmt and Clippy. All packages inherit the workspace's matching
`rust-version`. This is the supported, tested baseline; it is not a claim that
every dependency requires that exact compiler. Zed v1.26.2 itself pins 1.98.1.
Android/iOS target standard libraries must still be installed when building for
those platforms.

### Remaining Rust migration

The Android bridge still directly uses **jni 0.21.1**; **0.22.4** is available.
Its API migration affects `JNIEnv`, thread attachment and native entry points in
`crates/tape-mobile-bridge/src/{android,playback}.rs`. It needs Android target
compilation and a device/emulator test of discovery, pairing and Media3 playback.
The new lockfile also includes jni 0.22.4 transitively; that does not upgrade the
bridge's direct dependency.

## Mobile

- Updated Bun's `packageManager` pin from **1.3.13 to 1.4.4**, the current stable
  [Bun release](https://github.com/oven-sh/bun/releases/tag/bun-v1.4.4).
- Regenerated `bun.lock`: Bun 1.4.4 rejected the old local-module package names.
  Frozen installation now succeeds and both local Expo modules resolve.
- Refreshed packages within their existing manifest ranges, including the SDK 55
  patch line (**Expo 55.0.32**).
- Used `expo install --fix` to align **React Native 0.83.10**, **@types/react
  ~19.2.10** and **eslint-config-expo ~55.0.1** with SDK 55.
- Removed `react-native-svg.d.ts`, which shadowed the dependency's bundled types
  and omitted `Circle`, breaking TypeScript checking.

Larger upgrades remain available:

| Package/tool | Current baseline | Latest stable candidate |
| --- | --- | --- |
| Expo SDK | 55 | 58 (58.0.22) |
| React / React DOM | 19.2.0 | 19.3.1 |
| React Native | 0.83.10 | 0.88.1 |
| FlashList | 2.0.2 | 2.3.3 |
| Reanimated / Worklets | 4.2.1 / 0.7.4 | 4.7.1 / 0.13.1 |
| TypeScript | 5.9.x | 7.0.2 |
| ESLint | 9.x | 10.14.0 |
| Gradle override | 9.0.0 | 9.8.2 |

These versions are candidates, not a compatible installation set. Follow
[Expo's incremental upgrade procedure](https://docs.expo.dev/workflow/upgrading-expo-sdk-walkthrough/)
through SDK 56, 57 and 58, running `expo install --fix` and native builds at each
step. Let the selected SDK choose React, React Native, animation libraries and
lint tooling. Validate the custom Expo modules and Rust JNI bridge on Android
and iOS. Review `plugins/with-gradle-wrapper-version.js` against the selected
SDK's Android Gradle Plugin before updating or removing that override. Keep Java
17 as documented until the chosen native build stack is verified.

## Python specifications

No Python dependencies were changed in this pass. `specs/` is a prototype: its
replication test is unfinished and requests a `node` fixture that is not defined,
so it cannot currently validate dependency migrations.

The following newer PyPI releases are available relative to the declared minimums:

| Package | Declared minimum | Latest stable candidate |
| --- | --- | --- |
| fastapi | 0.136.1 | 0.162.0 |
| pyturso | 0.5.1 | 0.8.3 |
| sqlalchemy | 2.0.49 | 2.1.6 |
| uvicorn | 0.47.0 | 0.54.0 |
| pytest | 9.0.3 | 9.2.0 |
| pytest-asyncio | 1.3.0 | 1.4.1 |
| testcontainers | 4.14.2 | 4.15.0 |
| uv_build | >=0.7.19,<0.8.0 | 0.13.6 |

`httpx` 0.28.1 and `lorem` 0.1.1 are current. The installed
[uv 0.13.6](https://github.com/astral-sh/uv/releases/tag/0.13.6) is current.
The Python runtime is pinned to the 3.14 line in `specs/.python-version`.
Upgrade the build backend range explicitly, refresh with `uv lock --upgrade`,
and validate packaging and the prototype after completing its test fixture.

## Verification

Completed on Linux with the pinned Rust toolchain and Bun 1.4.4:

- `cargo check --workspace --all-targets --locked`: passed.
- `cargo fmt --all --check` and `git diff --check`: passed.
- `cargo clippy --workspace --all-targets --locked`: passed, with warnings in
  existing code (not run with `-D warnings`).
- `cargo test --workspace --locked --no-fail-fast`: **65 passed, 0 failed**
  after supplying the audio fixtures under `testdata/` and correcting two
  replication test helpers to initialize temporary databases with
  `Catalog::create` rather than opening nonexistent databases. The original
  database setup failures were reproduced on unchanged HEAD and its original
  lockfile before correcting the helpers. The fixtures remain Git-ignored.
- `bun install --frozen-lockfile`: passed.
- `bun --bun x tsc --noEmit`: passed.
- `bun --bun run lint`: passed with four existing warnings.
- `bun --bun x expo install --check`: passed.

The host lacked native development packages and passwordless sudo. For this
validation, Ubuntu development packages were downloaded and unpacked under
`/tmp/track-native`, with temporary compiler/pkg-config search paths. No system
packages or repository build configuration were changed for that workaround.
Normal installations should use the Ubuntu prerequisites in the root README.

Native desktop checks target Linux; they do not validate macOS, Windows, Android
or iOS, nor do compile checks prove rendering, focus, scrollbar dragging or
audio-device behavior. No GUI or native mobile runtime smoke test was performed.
