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

The mobile app is pinned to `bun@1.3.13` via `packageManager` and `bun.lock`.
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

Thin Expo module around `crates/tape-mobile-bridge`.

On Android it:
- compiles the Rust crate as `libtape_mobile_bridge.so` for Android ABIs;
- loads the shared library from Kotlin;
- opens the `tape-app` `AppShell` with Android-provided services and app-private storage paths;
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
5. `crates/tape-mobile-bridge` builds the Android service bundle:
   - `PlaybackService` currently uses the Rust dummy backend until an Android audio backend exists.
   - `AndroidAppStorage` receives Android app-private files/cache paths from Kotlin.
6. The bridge calls `tape_app::AppShell::open(config, build_services)` and stores the resulting
   `MobileBridge` in a process-global slot.

The important boundary is that `tape-app` does not decide whether it is running on Android.
It receives `PlaybackService` and `AppStorage` implementations from the platform entrypoint.
Android-specific code lives in the Android Expo module/JNI bridge, and desktop-specific code
lives in the desktop binary entrypoint.

#### Pairing database import on Android

Initial pairing transfers a catalog database snapshot from the main node, then ingests it into
Android's local catalog. The path is intentionally split into three steps:

1. The main node exports a stable SQLite snapshot before streaming it. `tape-catalog` runs
   `PRAGMA wal_checkpoint(TRUNCATE)`, copies the catalog DB to a temporary transfer file, fsyncs it,
   and `tape-replication` streams that snapshot instead of the live DB file. This avoids sending a
   main database file whose current contents still depend on WAL sidecar state.
2. Android downloads and promotes the snapshot through `AndroidAppStorage`. The incoming and
   import-ready files live under `<context.filesDir>/tape/database-imports`, next to the real catalog
   DB, not under `cacheDir`. The promoted file is fsynced before libsql opens it.
3. `tape-catalog::Catalog::ingest_database` attaches the downloaded snapshot to the existing local
   catalog connection with `ATTACH DATABASE ... AS incoming_catalog` and copies rows using
   `INSERT ... SELECT` statements inside one destination transaction.

The third step is important. Android/libsql produced `SQLite failure: disk I/O error` when the app
opened the downloaded DB through a second libsql connection and copied rows through Rust into the
local catalog transaction. Both files were valid SQLite databases and device storage was available,
but writes into `<context.filesDir>/tape/tape.db` failed during the cross-connection row copy. Keeping
the import inside the destination SQLite connection fixed the failure and gives table-specific errors
(`copy tracks failed`, `copy albums failed`, etc.) if a future import breaks.

---

## Relationship to Desktop Crates

The mobile app bridges into these Rust crates from the workspace:

| Crate | Role | Status |
|-------|------|--------|
| `tape-mobile-bridge` | Mobile DTO facade and Android JNI exports | Linked on Android |
| `tape-app` | AppShell, commands, subscriptions, view models | Linked on Android |
| `tape-core` | Shared types (NodeId, DeviceId, TrackId, etc.) | Linked through Rust bridge |
| `tape-catalog` | Business logic, operations journal, materialized state | Linked through Rust bridge |
| `tape-protocol` | Replication request/response types | Linked through Rust bridge |
| `tape-replication` | Sync engine, blob transfer | Linked through Rust bridge |

`crates/tape-mobile-bridge` is compiled as both an `rlib` and an Android `cdylib`. The Expo module Kotlin code calls it through JNI.

The standalone `tape-discovery` module remains available for platform-native discovery experiments, but the main mobile app UI talks to the Rust-backed app bridge.

---

## Development Notes

- **Java 17 required** for Android builds (Java 25 is too new for Gradle)
- **Expo SDK 54** / React Native 0.81
- **New Architecture enabled** (`newArchEnabled: true` in app.json)
- **Cannot use Expo Go** once native modules are added — must use dev client (`npx expo run:android`)
- Build artifacts: `android/app/build/outputs/apk/debug/app-debug.apk`

## Skills

See `.agents/skills/` for detailed guides on:
- `building-native-ui/` — animations, tabs, headers, visual effects, etc.
- `expo-dev-client/` — building and distributing dev clients
- `expo-module/` — creating Expo native modules (the pattern used for tape-discovery)
