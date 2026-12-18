# Development builds

Every push to `main`, merges included, starts the [GitLab pipeline](https://gitlab.com/timete_OS/tape/-/pipelines?ref=main).
Pushes to `develop` and other branches run no pipeline.
Once the build jobs pass on `main`, the `release` job signs `SHA512SUMS`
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
| macOS | Apple Silicon app in a DMG, Developer ID signed and notarized | `bash apps/desktop/scripts/bundle-macos.sh --dmg` (ad hoc signed) |
| Windows | x86-64 executable with embedded assets, and an unsigned Microsoft Store package (MSIX) | `./ci/windows.ps1` in PowerShell with the MSVC Rust target and Windows SDK installed |
| Play Store | Signed ARM64 bundle for the Google Play closed test (manual) | `cd apps/mobile && bunx eas-cli build -p android --profile production --auto-submit` |
| iOS | TestFlight build for the external testers, built and signed on EAS (manual) | `cd apps/mobile && bunx eas-cli workflow:run .eas/workflows/testflight.yml` |
| Website | Static files in `public/` | Open [website/index.html](../website/index.html) |
| E2E | Offline desktop E2E tests and recording replays | `BIN=target/debug/tape ./ci/e2e.sh` |
| Release | Signed `SHA512SUMS.sig` (ML-DSA-87) + `SHA512SUMS.rsa.sig` (RSA-8192 fallback), Generic Package Registry upload, and GitLab Release | Runs automatically on `main` |

## Releasing

`main` has one squash commit per release, and each is merged back into
`develop` so the next squash only covers newer commits. Never commit on `main`
directly. Enable the repository's aliases once per clone, then release with:

    git config include.path ../.gitconfig
    git release "Summary of this release"

`git release` ([.gitconfig](../.gitconfig)) updates both branches from
`origin`, squashes `develop` into `main`, merges `main` back into `develop` and
pushes both atomically. It stops before pushing if any step fails. The push to
`main` starts the pipeline, which names the release `v<date>-<pipeline number>`
and creates its tag.

## Linux

Install the [native build dependencies](../README.md#building-tape) to build locally.
Unpack the archive and run `./tape/bin/tape` in a Wayland session. Keep
`share/tape/assets` next to `bin`. Run `openssl pkeyutl -verify -pubin -inkey ci/release-signing.pub -rawin -in SHA512SUMS -sigfile SHA512SUMS.sig`
(or on OpenSSL < 3.5: `openssl dgst -sha512 -sigopt rsa_padding_mode:pss -sigopt rsa_pss_saltlen:digest -verify ci/release-signing-rsa.pub -signature SHA512SUMS.rsa.sig SHA512SUMS`)
and `sha512sum -c --ignore-missing SHA512SUMS` to verify a downloaded release,
or install directly with [website/install.sh](../website/install.sh).

## macOS

The `macos` job rents an Apple Silicon Mac from Namespace for the build only.
It exchanges its GitLab ID token (audience `https://namespace.so`) for a
one-hour Namespace credential, through a trust relationship that accepts only
`main` pipelines of this project (`nsc auth trust-relationships list`).
`ci/macos.sh` creates the Mac with a 20-minute deadline, sends it the source,
runs `ci/macos-build.sh` there, copies the DMG back and destroys the Mac,
which takes about five minutes. The Mac signs the app and the DMG with
`rcodesign` and the Developer ID Application certificate
(`TAPE_MACOS_SIGNING_P12_B64`, `TAPE_MACOS_SIGNING_P12_PASSWORD`), with the
hardened runtime and no keychain. The job then notarizes and staples the DMG
from Linux with the App Store Connect API key (`TAPE_ASC_API_KEY_P8_B64`), so
waiting on Apple costs no Mac time. The job may fail without blocking the
release, which then ships without a DMG. To renew the certificate, create a
Developer ID Application certificate from a new CSR, export it with its key
as a `.p12` and replace both variables.

## Windows

The `windows` job uses the GitLab-hosted `saas-windows-medium-amd64` runner.
The release job includes `tape-windows-x86_64.exe` in the same signed manifest
as the Linux and macOS packages when the Windows job succeeds. Run the
executable from a folder writable by your Windows user to enable in-place
updates. The installed app replaces the executable on exit after verifying
the release signature and checksum. The Windows SDK supplies `fxc.exe`,
`makepri.exe` and `makeappx.exe`. Set `GPUI_FXC_PATH` if `fxc.exe` is
installed outside the standard SDK location.

The job also packs the same executable into
`dist/store/tape-windows-x86_64.msix` for the Microsoft Store, from
[apps/desktop/windows](../apps/desktop/windows). The release job does not
publish it. Download it from the `windows` job's artifacts and upload it to a
new submission in Partner Center (product `9P0HC7DXSVBG`), which signs it.
Its version comes from the release tag: `v2026.12.18-123` becomes
`2026.1218.123.0`. The manifest's identity must match Partner Center's
"Product identity" page. Its restricted capabilities need a justification in
the submission: `runFullTrust` because Tape is a desktop app, and
`unvirtualizedResources` so the library in `%LOCALAPPDATA%\tape` is shared
with the standalone executable and kept when the Store app is uninstalled.

## Mobile store builds

Start `ios` (TestFlight) or `play-store` (Google Play closed test, track `alpha`) manually
from a regular `main` pipeline. Both require the masked GitLab variable
`EXPO_TOKEN`. GitLab finishes when EAS queues the work. Follow the build and
submission on expo.dev. EAS increments the build number or version code remotely.
`ios` runs the EAS workflow [testflight.yml](../apps/mobile/.eas/workflows/testflight.yml):
it builds, uploads to App Store Connect, waits for processing, then adds the
build to the TestFlight group `External Testers` and submits it for Beta App
Review. Renaming that group in App Store Connect breaks the workflow.

Manage credentials from `apps/mobile` with `eas credentials -p ios` or
`eas credentials -p android`. For iOS, EAS stores the distribution certificate,
provisioning profiles and App Store Connect API key. For Android, assign the
upload keystore and Google service account for Play Store submissions to
`com.timo_obrecht.tape`. Promote releases to production in Play Console.
Android testers join the Google Group
[get-taped](https://groups.google.com/g/get-taped), the closed test's tester
list, then opt in at <https://play.google.com/apps/testing/com.timo_obrecht.tape>.

## Website

To publish website changes without building or releasing anything, push to
`main` with `git push -o ci.variable="TAPE_WEBSITE_ONLY=1"`: the pipeline then
runs only the `website` job.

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

On `main`, the `e2e` job is manual: start it from the pipeline once `linux` has
finished. The release does not wait for it, because replays time out on the
shared runners. Run it locally instead, as `main` would:

```sh
gitlab-ci-local --variable CI_COMMIT_BRANCH=main --variable CI_PIPELINE_SOURCE=push \
  --privileged --volume %gcl-cert%:/certs --needs e2e
```

`--privileged` lets Docker run inside the job, and the `%gcl-cert%` volume
shares the Docker-in-Docker TLS certificates between the job and its service.

The job unpacks
the Linux archive built by `linux`, builds the `tape-ui-e2e` Docker image, validates
all scenario YAML files and Python types, runs the Docker desktop test, and replays
every recording in [e2e/recordings](../e2e/recordings) offline via `e2e-test`.
