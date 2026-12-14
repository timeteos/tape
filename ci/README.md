# Development builds

Every push to `main`, merges included, starts the [GitLab pipeline](https://gitlab.com/timete_OS/tape/-/pipelines?ref=main).
Pushes to `develop` and other branches run no pipeline.
Once the build and E2E jobs pass on `main`, the `release` job signs `SHA512SUMS`
with ML-DSA-87 (`TAPE_RELEASE_SIGNING_KEY_B64`, CNSA 2.0 / FIPS 204) and an
RSA-8192 fallback (`TAPE_RELEASE_SIGNING_RSA_KEY_B64`, PSS + SHA-512, for
OpenSSL < 3.5), uploads the binaries to the GitLab Generic Package Registry,
and publishes a [GitLab Release](https://gitlab.com/timete_OS/tape/-/releases)
with permanent `permalink/latest/downloads/<file>` links. Job artifacts also stay
available for 14 days. These builds are for testing and may require a fresh
library. Use the same commit on devices you intend to pair.

| Job | Output | Run locally from the repository root |
| --- | --- | --- |
| Linux | x86-64 archive with the executable and assets | `./ci/linux.sh` |
| Android | ARM64 APK using Expo's development signing key | `./ci/android.sh` in a fresh checkout |
| macOS | Ad hoc signed app in a DMG for the runner's architecture | `bash apps/desktop/scripts/bundle-macos.sh --dmg` |
| iOS | TestFlight build, built and signed on EAS Build (manual) | `cd apps/mobile && bunx eas-cli build -p ios --profile production --auto-submit` |
| Website | Static files in `public/` | Open [website/index.html](../website/index.html) |
| E2E | Offline desktop E2E tests and recording replays | `BIN=target/debug/tape ./ci/e2e.sh` |
| Release | Signed `SHA512SUMS.sig` (ML-DSA-87) + `SHA512SUMS.rsa.sig` (RSA-8192 fallback), Generic Package Registry upload, and GitLab Release | Runs automatically on `main` |

## Linux

Install the [native build dependencies](../README.md#building-tape) to build locally.
Unpack the archive and run `./tape/bin/tape` in a Wayland session. Keep
`share/tape/assets` next to `bin`. Run `openssl pkeyutl -verify -pubin -inkey ci/release-signing.pub -rawin -in SHA512SUMS -sigfile SHA512SUMS.sig`
(or on OpenSSL < 3.5: `openssl dgst -sha512 -sigopt rsa_padding_mode:pss -sigopt rsa_pss_saltlen:digest -verify ci/release-signing-rsa.pub -signature SHA512SUMS.rsa.sig SHA512SUMS`)
and `sha512sum -c --ignore-missing SHA512SUMS` to verify a downloaded release,
or install directly with [website/install.sh](../website/install.sh).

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

## iOS

The `ios` job is manual: start it from a `main` pipeline. It uploads the
source to EAS Build, which builds on Expo's Macs, signs with the distribution
certificate and provisioning profiles stored on EAS, and submits to TestFlight
with the App Store Connect API key stored on EAS. The job needs only the
masked CI/CD variable `EXPO_TOKEN` (an Expo access token); without it the job
is omitted. EAS numbers builds itself (`appVersionSource: remote`). Follow the
build and submission on expo.dev. Manage credentials with
`eas credentials -p ios` in `apps/mobile`.

## Website

The website needs no build tools. Keep the image path relative to the HTML
so the site also works under a GitLab Pages project subdirectory.
The page shows AVIF previews (`website/previews/`) and links the full
screenshots (`website/screenshots/`). Make a preview with FFmpeg, 1800 px wide
for desktop screenshots and 750 px for phone ones:

    ffmpeg -i website/screenshots/home.png -frames:v 1 -vf scale=1800:-2:flags=lanczos \
      -c:v libaom-av1 -still-picture 1 -crf 30 -pix_fmt yuv420p website/previews/home.avif

Keep the `width` and `height` of its `<img>` in `index.html` equal to the preview's size.
On each push to `main`, the `website` job automatically publishes to GitLab
Pages as soon as the site is built, independently of the app builds.
The project's Pages access setting controls who can see it.

## E2E

On `main`, the `e2e` job runs in stage `test` after `linux` finishes. It unpacks
the Linux archive built by `linux`, builds the `tape-ui-e2e` Docker image, validates
all scenario YAML files and Python types, runs the Docker desktop test, and replays
every recording in [e2e/recordings](../e2e/recordings) offline via `e2e-test`.
