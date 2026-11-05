# tape-mobile

The mobile app's Rust entry point, alongside its Expo bindings. Like
`apps/desktop`, it opens `TapeApp` with platform services. It maps JavaScript
commands to app commands and app views to DTOs; feature code belongs in the
feature crates ([ADR 0002](../../../docs/decisions/0002-crate-layout.md), rule 9).

Cargo builds `tape-mobile` as an rlib and a single cdylib, `libtape_mobile.so` on
Android. The JS package stays `tape-mobile-bridge`, the Expo module stays
`TapeMobileBridge`, and the Kotlin/Swift class names stay stable. The mobile app
links this package with `link:./native`; no package under `crates/` depends on it.

iOS is an explicit stub; building and linking the Rust entry point there is pending.

The Android Gradle task resolves the workspace four levels above `android/`,
tracks Rust inputs in this folder and `crates/`, and builds the ABIs selected by
`reactNativeArchitectures`. `checkJniExports` scans Kotlin externals in both this
folder and the feature crates and checks every symbol in the shared library.
The player and downloader install their own hosts before Rust opens the app.

From the workspace root:

```sh
cargo test -p tape-mobile
cargo clippy -p tape-mobile --all-targets -- -D warnings
python3 -m unittest discover -s apps/mobile/native/android/tools -p 'test_*.py'
```

See [the mobile README](../README.md) for prebuild, Android builds and device setup.
