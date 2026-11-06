# Device names

`tape-device-name` reads an OS display name without depending on the library,
network protocol, or UI. Platform modules and dependencies are selected with
`target_os`; Android does not compile the Linux reader, and iOS does not link
the macOS framework.

- macOS: `SCDynamicStoreCopyComputerName` (Computer Name, not the DNS hostname).
- Linux: systemd's `PRETTY_HOSTNAME` in `/etc/machine-info`, then `gethostname`.
  Files are reread on each request; no environment snapshot or subprocess.
- Windows: `GetComputerNameExW(ComputerNamePhysicalDnsHostname)`.
- iOS: `apps/mobile/native/ios/DeviceName.swift` supplies `UIDevice.current.name`
  at bridge startup. On iOS 16+, the personalized name requires Apple's
  `com.apple.developer.device-information.user-assigned-device-name`
  entitlement; without it the system supplies a generic name.
- Android: `apps/mobile/native/android/src/main/java/expo/modules/tapemobilebridge/DeviceName.kt`
  supplies `Settings.Global["device_name"]`, falling back to `Build.MODEL`.
  Availability of the setting depends on the OS/vendor.

An unavailable read keeps the last known name. The config database retains
that fallback across launches; a fresh native name replaces it. Identity and
membership IDs never derive from the name.

The app accepts a `DeviceNameProvider` service for native readers and tests.
The default desktop reader fetches on library creation/join, library opening,
and when the desktop library settings modal opens. A changed name emits the
existing replicated `RenameDevice` operation for the current membership.
The local detail row and member list share that catalog name. This does not
install background OS watchers. Mobile currently refreshes its native name
on bridge startup, not while the bridge remains open.

## Validation

Run `cargo test -p tape-device-name -p tape-app -p tape` on the desktop host.
With the corresponding Rust standard libraries installed, verify isolation:

```sh
cargo check -p tape-device-name --target aarch64-apple-darwin
cargo check -p tape-device-name --tests --target x86_64-unknown-linux-gnu
cargo check -p tape-device-name --target x86_64-pc-windows-gnu
cargo check -p tape-device-name --target aarch64-linux-android
cargo check -p tape-device-name --target aarch64-apple-ios
cargo check -p tape-device-name --target aarch64-apple-ios-sim
```

On macOS with Xcode, also check the Rust mobile integration using
`cargo check -p tape-mobile --features uniffi --target aarch64-apple-ios`
(and `aarch64-apple-ios-sim`). Full Swift/Kotlin application builds additionally
require their Expo/CocoaPods/Android SDK environments.
