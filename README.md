# Tape

**English** · [Français](README.fr.md) · [tapeplayer.app](https://tapeplayer.app)

**Your music, in sync.** *(In development)*

Tape is a music player for people who own their music. It lets you sync your library across all your devices. Tape aims to be fast, simple and elegant (not quite there yet).

<p>
  <a href="website/screenshots/home.png"><img src="website/screenshots/home.png" alt="Tape Home on desktop, with recently played albums and Pink Floyd’s Animals open" width="580"></a>
  <a href="website/screenshots/mobile_player.PNG"><img src="website/screenshots/mobile_player.PNG" alt="Tape playing Atoms for Peace by Four Tet on a phone" width="172"></a>
</p>

## Install

Prefer compiling it yourself? See [Building Tape](#building-tape).

- **Linux (x86-64, Wayland)**:
  ```sh
  curl -fsSL https://tapeplayer.app/install.sh | sh
  ```
  Run this in a terminal on an x86-64 computer running Wayland ([read the script](website/install.sh)).
- **macOS**:
  - **Apple silicon**: [Download the .dmg](https://gitlab.com/timete_OS/tape/-/releases/permalink/latest/downloads/tape-macos-arm64.dmg)
  - **Intel**: You should install Linux on your machine. Then Tape is one command away.
- **Windows (x86-64)**:
  [Download the .exe](https://gitlab.com/timete_OS/tape/-/releases/permalink/latest/downloads/tape-windows-x86_64.exe) — Put it in a folder you can write to for automatic updates. No idea how this operating system works, you are on your own.
- **iOS**:
  [Join the TestFlight beta](https://testflight.apple.com/join/x7BkBg4X), then pair it with Tape on your computer.
- **Android**:
  1. [Join the beta testers group](https://groups.google.com/g/get-taped) — click “Join group” with the Google account your phone uses.
  2. [Become a tester](https://play.google.com/apps/testing/com.timo_obrecht.tape) — same account. If the page says the app isn’t available, wait a few minutes and reload.
  3. [Install Tape from Google Play](https://play.google.com/store/apps/details?id=com.timo_obrecht.tape) — on your phone, then pair it with Tape on your computer.

## The story

*I just wanted my music on my phone.*

I started listening to music on an old iPod of my dad’s. A first-generation iPod shuffle with 512 MB of storage, enough for about 300 songs back then. To choose what went on it, I had to sync it from the family iMac. I had my own playlist that I kept updating as I explored the computer’s main music library.

Years go by. I go through a few devices before I get my first phone. A Samsung Galaxy Trend Lite, a horrible single-core CPU, 512 MB of RAM. Pure misery. To keep my music in sync, I switch to Google Play Music. It’s brilliant. You can upload your own audio files and Google hosts them for free, so you can get to them on all your devices.

Years go by. Google Play Music dies. I have an iPhone and I’m back to using iTunes to sync my music. I run Linux on my computer, so once again I have to wait until I’m back at the family iMac to add songs to my phone. And iTunes is absolute garbage at syncing. Everything barely works and feels half-baked. You can tell the paid streaming service takes priority.

Years go by and I’m sick of it. Sick of putting up with Apple’s ugly, illegible, inconsistent UI, sick of iTunes bugs and sick of having to use macOS as the platform turns into a permanent circus designed for people who don’t like using a computer.

Years go by, science and venture capital give us tireless demigods that code better than I ever will. Now I can build the software I’ve been missing by whispering into their ears for a few pennies, and it fills me with joy, wonder and a mild urge to shoot Luddites.

I’ve been using Tape since December 10, 2026. I’ve spent a lot of time on my desktop editing my library, I listen to it on my phone, and I think I like it.

## What it does

### Sync your library

Pair your phone with a code; your devices talk directly over your local network, with no server in between. Tag an album on your computer and it shows up on your phone, with the same cover, description and track order, and the phone keeps the tags you choose downloaded for offline listening.

<p>
  <a href="website/screenshots/tag-and-tracklist.png"><img src="website/screenshots/tag-and-tracklist.png" alt="The lendemain tag on desktop with its cover, description and tracks, beside the tracklist playing Rewind by Sylvan Esso" width="580"></a>
  <a href="website/screenshots/mobile_library.PNG"><img src="website/screenshots/mobile_library.PNG" alt="Mobile library showing the same lendemain cover alongside the amis tag" width="172"></a>
</p>

### Give music

You own your music, so you can give it away. Whether it’s the new album of a niche band or your excellent compilation, share it with your friends in person. Handy for giving your crush a playlist. You just have to be in the same room 👉👈

<p>
  <a href="website/screenshots/give-code.png"><img src="website/screenshots/give-code.png" alt="A phone giving the amis tag: its mountain cover, 63 tracks, a QR code and the same code in letters" width="240"></a>
  <a href="website/screenshots/give-offer.png"><img src="website/screenshots/give-offer.png" alt="Another phone being offered it: “iPhone gives you amis”, with the same cover and the Accept and Decline buttons" width="240"></a>
</p>

### Control any player

Control any device from any device. It works well (provided your network isn’t shitty).

<p>
  <a href="website/screenshots/remote-player.PNG"><img src="website/screenshots/remote-player.PNG" alt="The Choose player sheet on a phone, listing this phone, an iPhone 17, BatLaptop playing Radioactivity by Kraftwerk and a Mac, with a volume slider under each computer" width="240"></a>
</p>

### Find it anyway

Good full-text search (for real, I spent time evaluating it).

<p>
  <a href="website/screenshots/fulltext-search.PNG"><img src="website/screenshots/fulltext-search.PNG" alt="Mobile search for “rhe neatles” listing Tomorrow Never Knows, the Beatles, Revolver and Abbey Road" width="240"></a>
</p>

### Rank your tracks, two at a time

You get to experience the feeling of having to choose one of your children to sacrifice in order to finally create a mathematically correct ranking of your songs.

<p>
  <a href="website/screenshots/elo-ranking.PNG"><img src="website/screenshots/elo-ranking.PNG" alt="A duel between Close To Me by the Cure and Calling All The Gods by Feist, above the ranking led by Home by LCD Soundsystem" width="240"></a>
</p>

### Listening stats

You’ll finally be able to answer “So, what kind of music are you into?” *(No screenshot yet — ugly for now.)*

### Powerful metadata editing

Edit titles, albums, covers, and several artists per track with their sort names. Library care goes through your whole library for what needs fixing: artist names that hold two artists, missing sort names, missing info and covers, split albums, duplicates. One click fixes it, and the change syncs to your other devices.

<p>
  <a href="website/screenshots/library-care.png"><img src="website/screenshots/library-care.png" alt="Library care on desktop: 353 things to look at in 7057 tracks, suggesting to split “The Velvet Underground &amp; Nico” into two artists and to set sort names" width="380"></a>
  <a href="website/screenshots/metadata-edition.png"><img src="website/screenshots/metadata-edition.png" alt="The Edit track dialog on desktop for Laugh Track by the National and Phoebe Bridgers, with its cover, two artists and their sort names" width="380"></a>
</p>

## Roadmap

*Where it’s at.*

### Done

- [x] Music playback
- [x] Sync between devices
- [x] Background downloads on mobile
- [x] Listening stats
- [x] Cool scrollbar
- [x] Good library editing tool
- [x] AirPlay 1
- [x] Fast scrolling on the 2014 Galaxy A3 (quad-core Snapdragon 410, 1.2 GHz, 1.5 GB of RAM)
- [x] Better mobile gestures (still not great)
- [x] Artist images
- [x] Volume normalization (done per album, which isn’t ideal)
- [x] (Minimal) lyrics support
- [x] Drag and drop files for both import and export
- [x] Correct onboarding information
- [x] Accurate sync indicators (pairing, syncing, last synced, failed)
- [x] Installation and updates
- [x] Bug reports and basic telemetry: counts and system details, never names, titles or paths. One switch in Settings turns it off, and Settings shows exactly what is sent.
- [x] Remote control
- [x] Give tracks to another library (used to be under “probably never will”)

### Before release

- [ ] Make track switching fast on the A3
- [ ] Agent-driven tests
- [ ] A real sort name for “The” bands (`Cure, The`) instead of a hack

### After release

- [ ] Sort out the mess in Settings
- [x] Save the playback position (mobile systems kill the app quickly)
- [ ] Rework the home screen
- [ ] Theme customization
- [ ] Mini-player
- [ ] Switch libraries
- [ ] AirPlay on Android
- [ ] Headless version for NAS devices
- [ ] Automatic lyrics import (or generation by a tiny neural network?)
- [ ] Lots of languages

### Never

- SD card support on Android
- “Liquid Glass” UI

### I’d like to, but probably never will

- Bandcamp integration
- Google Cast? Does it still exist?
- Rewrite in Bend
- Remove GPUI and compile directly to Xe, gfx and agx

## Building Tape

The Rust toolchain is pinned in [rust-toolchain.toml](rust-toolchain.toml). Install `rustup` and it will fetch the right version automatically on the first Cargo command. Release builds pass `--no-default-features` to omit GPUI’s debug frame-time overlay.

### Linux

Requires a Wayland session. On Ubuntu / Debian, install the native build dependencies first:

```sh
sudo apt-get install build-essential pkg-config cmake libclang-dev libasound2-dev \
  libxkbcommon-dev libfontconfig-dev libwayland-dev libssl-dev libzstd-dev
```

Build and run Tape:

```sh
cargo run --release --locked -p tape --no-default-features
```

To add Tape to your desktop application menu, run `./apps/desktop/scripts/install-linux.sh`. To build a standalone release archive in `dist/`, run `./ci/linux.sh`.

### macOS

Requires Xcode Command Line Tools (`xcode-select --install`) and `rustup`.

Build and run directly:

```sh
cargo run --release --locked -p tape --no-default-features
```

Or build an ad-hoc signed `Tape.app` bundle (required for native macOS notifications) and `.dmg` in `dist/`:

```sh
bash apps/desktop/scripts/bundle-macos.sh --dmg
```

Omit `--dmg` for a debug `Tape.app` bundle in `target/desktop/`.

### Windows

Requires Visual Studio Build Tools, the Windows SDK (for `fxc.exe`), and the `x86_64-pc-windows-msvc` Rust toolchain.

In PowerShell (set `$env:GPUI_FXC_PATH` if `fxc.exe` is not on `PATH`):

```powershell
cargo build --release --locked -p tape --bin tape --no-default-features
```

The release executable (`target\release\tape.exe`) embeds its icons and fonts. You can also run `./ci/windows.ps1` to locate `fxc.exe` automatically and build `dist\tape-windows-x86_64.exe` along with an unsigned MSIX package in `dist\store\`.

### Checks and tests

```sh
cargo check --workspace --all-targets --locked
cargo test --workspace --locked
```

To replay the desktop E2E test recordings offline on Linux (requires Docker, `uv`, and FFmpeg; no API key needed):

```sh
cargo build --locked -p tape --bin tape --no-default-features
docker build -t tape-ui-e2e e2e
cd e2e
uv run --locked e2e-test
```

Pass a recording path to replay a single test (e.g. `uv run --locked e2e-test recordings/<name>.zip`), or run `BIN=target/debug/tape ./ci/e2e.sh` from the repository root to run the full E2E CI script.

See also the instructions for [mobile apps](apps/mobile/README.md), [desktop UI tests](e2e/README.md), [CI & releases](ci/README.md), and the [architecture decisions](docs/decisions/README.md).
