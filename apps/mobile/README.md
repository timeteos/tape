# Tape Mobile

Cross-platform mobile app (Android & iOS) for [Tape](../../README.md), a personal music player with local library sync between devices.

## Quick Start

```bash
# Install dependencies
npm install

# Run on Android (requires connected device or emulator)
export JAVA_HOME=/usr/lib/jvm/java-17-openjdk-amd64
export ANDROID_HOME=$HOME/Android/Sdk
npx expo run:android

# Regenerate native projects after adding native modules
npx expo prebuild --platform android --clean
```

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
    (tabs)/               # Tab navigator
      index.tsx           # Discovery screen (scan for Tape nodes)
      explore.tsx         # Placeholder
    _layout.tsx           # Root layout
    modal.tsx             # Modal route
  modules/                # Local Expo native modules
    tape-discovery/       # mDNS/NSD discovery module
  components/             # Shared React Native components
  constants/              # Theme, config
  hooks/                  # Custom hooks
  assets/                 # Images, fonts
```

### Native Modules

Native modules live in `modules/` and are linked as local dependencies in `package.json` (e.g. `"tape-discovery": "./modules/tape-discovery"`).

After creating or modifying a native module:
1. Run `npm install` (creates symlink in node_modules)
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

---

## Relationship to Desktop Crates

The mobile app will eventually bridge into these Rust crates from the workspace:

| Crate | Role | Status |
|-------|------|--------|
| `tape-core` | Shared types (NodeId, DeviceId, TrackId, etc.) | Not yet linked |
| `tape-catalog` | Business logic, operations journal, materialized state | Not yet linked |
| `tape-protocol` | Replication request/response types | Not yet linked (discovery reimplemented natively) |
| `tape-replication` | Sync engine, blob transfer | Not yet linked |

The plan is to create a `crates/tape-mobile-ffi` crate that exposes a C FFI (or UniFFI) from these crates, compiled via `cargo-ndk` for Android and standard cross-compilation for iOS. The Expo module Kotlin/Swift code would call into this library via JNI / C bridge.

For now, **discovery is implemented natively** in Kotlin (Android NsdManager) rather than through Rust, because:
- `mdns-sd` crate uses multicast sockets that Android restricts
- NsdManager is the platform-blessed API with proper lifecycle handling
- It's simpler for a first iteration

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
