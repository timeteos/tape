# Development builds

Every push to `main`, merges included, starts the [GitLab pipeline](https://gitlab.com/timete_OS/track/-/pipelines?ref=main).
Pushes to `develop` and other branches run no pipeline.
Open a successful job and download its artifacts. GitLab keeps the archives
for 14 days, subject to the project's retention settings. Each binary job
includes a SHA-256 manifest. These builds are for testing and may require a
fresh library. Use the same commit on devices you intend to pair.

| Job | Output | Run locally from the repository root |
| --- | --- | --- |
| Linux | x86-64 archive with the executable and assets | `./ci/linux.sh` |
| Android | ARM64 APK using Expo's development signing key | `./ci/android.sh` in a fresh checkout |
| macOS | Ad hoc signed app in a DMG for the runner's architecture | `bash apps/desktop/scripts/bundle-macos.sh --dmg` |
| Website | Static files in `public/` | Open [website/index.html](../website/index.html) |
| E2E | Offline desktop E2E tests and recording replays | `BIN=target/debug/tape ./ci/e2e.sh` |

## Linux

Install the [native build dependencies](../README.md#building-tape) to build locally.
Unpack the archive and run `./tape/bin/tape` in a Wayland session. Keep
`Resources/assets` next to `bin`. Run `sha256sum -c SHA256SUMS` from the
downloaded artifact's `dist` directory to check the archive.

## Android

Use JDK 21, Node 24, the Bun version from [package.json](../apps/mobile/package.json),
Android SDK 37 with NDK 27.1.12297006 and the Rust `aarch64-linux-android` target.
The job generates the native project from Expo configuration. A local build
needs a fresh checkout because an existing ignored Android project can retain
old settings. The APK is for testing only. Do not use the development key for
store releases or assume it matches an existing installation.

## macOS

To enable the DMG on each push, register a trusted Mac shell runner with
Xcode, Rustup and the native build dependencies. Set the GitLab CI/CD variable
`TAPE_MACOS_RUNNER` to its unique runner tag. Without this variable the job
is omitted. The DMG has no Developer ID signature or Apple notarization.

## Website

The website needs no build tools. Keep the image path relative to the HTML
so the site also works under a GitLab Pages project subdirectory.
On each push to `main`, the `website` job automatically publishes to GitLab
Pages as soon as the site is built, independently of the app builds.
The project's Pages access setting controls who can see it.

## E2E

On `main`, the `e2e` job runs in stage `test` after `linux` finishes. It unpacks
the Linux archive built by `linux`, builds the `tape-ui-e2e` Docker image, validates
all scenario YAML files and Python types, runs the Docker desktop test, and replays
every recording in [e2e/recordings](../e2e/recordings) offline via `e2e-test`.
