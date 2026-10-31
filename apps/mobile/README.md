# Tape Mobile

Cross-platform mobile app (Android & iOS) for [Tape](../../README.md), a personal music player with local library sync between devices.

> **Out of date with the Rust core.** Networking (pairing, joining a library,
> downloads) was removed from the core and the mobile bridge to be rebuilt
> on `tape-network` (see [ADR 0002](../../docs/decisions/0002-crate-layout.md)).
> The bridge no longer exports the pairing and download entry points, and the
> mobile app has not been updated: it does not build against the bridge as is.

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
    index.tsx             # Tape mobile screen
    _layout.tsx           # Root layout
  modules/                # Local Expo native modules
    tape-discovery/       # mDNS/NSD discovery module
    tape-mobile-bridge/   # Rust-backed app shell bridge
  assets/                 # Images, fonts
```

### Native Modules

Native modules live in `modules/` and are linked as local dependencies in `package.json` (e.g. `"tape-discovery": "./modules/tape-discovery"`).

After creating or modifying a native module:
1. Run `bun install --frozen-lockfile` (creates symlink in node_modules)
2. Run `npx expo prebuild --platform android --clean` (regenerates native project)
3. Rebuild with `npx expo run:android`

Metro cache may need clearing after module changes: `npx expo start --dev-client --clear`

### `modules/tape-discovery/`

Uses Android's **NsdManager** to browse for `_tape._tcp.` services on the local network. This matches the mDNS service type advertised by the desktop app's `tape-replication` crate.

**API:**
- `startDiscovery()` / `stopDiscovery()` — start/stop NSD browsing
- `addPeerFoundListener(cb)` — fires with `{ nodeId, deviceName, address, port }`
- `addPeerLostListener(cb)` — fires with `{ nodeId }`

**TXT record keys** (must match desktop `tape-replication` crate):
- `node_id` — unique node identifier
- `device_id` — device identifier
- `device_name` — human-readable name

iOS implementation is stubbed (Network.framework `NWBrowser`).

### `modules/tape-mobile-bridge/`

Thin Expo module around `crates/mobile-bridge`.

On Android it:
- compiles the Rust crate as `libtape_mobile_bridge.so` for Android ABIs;
- loads the shared library from Kotlin;
- opens the `tape-app` `TapeApp` with Android-provided services and app-private storage paths;
- exposes snapshot and command methods to React Native.

The React Native UI calls this through `src/tape/client.ts`.

iOS is currently an explicit stub and still needs a native Rust build/link path.

#### Android startup path

The Android app starts the Rust app lazily from the Expo native module, not from React
Native filesystem APIs:

1. React Native calls a method on `tape-mobile-bridge` through `src/tape/client.ts`.
2. `TapeMobileBridgeModule.ensureOpen()` runs in Kotlin before the native command.
3. Kotlin resolves Android app-private paths:
   - database: `<context.filesDir>/tape/tape.db`
   - blobs/media: `<context.filesDir>/tape/files`
   - artwork/cache root: `<context.cacheDir>/tape`
   - database import staging: `<context.filesDir>/tape/database-imports`
4. Kotlin calls JNI `nativeOpen(deviceId, dbPath, filesPath, cachePath)`.
5. `crates/mobile-bridge` configures `TapeAppConfig` with the Android app-private files/cache
   paths and passes the Android audio backend to `TapeApp`.
6. The bridge calls `tape_app::TapeApp::open_with_audio_backend(config, backend)` and stores the resulting
   `MobileBridge` in a process-global slot.

The important boundary is that subsystem traits live in their own crates, while `tape-app/src/app.rs`
assembles the concrete app services. Android-specific code stays in the Android Expo module/JNI
bridge, and desktop-specific code stays in the desktop binary entrypoint.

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
| `tape-mobile-bridge` | Mobile DTO facade and Android JNI exports | Linked on Android |
| `tape-app` | TapeApp, commands, subscriptions, view models | Linked on Android |
| `tape-core` | Shared types (NodeId, DeviceId, TrackId, etc.) | Linked through Rust bridge |
| `tape-catalog` | Business logic, operations journal, materialized state | Linked through Rust bridge |

`crates/mobile-bridge` is compiled as both an `rlib` and an Android `cdylib`. The Expo module Kotlin code calls it through JNI.

The standalone `tape-discovery` module remains available for platform-native discovery experiments, but the main mobile app UI talks to the Rust-backed app bridge.

---

## Development Notes

- **Java 17 required** for Android builds (Java 25 is too new for Gradle)
- **Expo SDK 55** / React Native 0.83.10
- **New Architecture enabled** (`newArchEnabled: true` in app.json)
- **Cannot use Expo Go** once native modules are added — must use dev client (`npx expo run:android`)
- Build artifacts: `android/app/build/outputs/apk/debug/app-debug.apk`

## Skills

See `.agents/skills/` for detailed guides on:
- `building-native-ui/` — animations, tabs, headers, visual effects, etc.
- `expo-dev-client/` — building and distributing dev clients
- `expo-module/` — creating Expo native modules (the pattern used for tape-discovery)
