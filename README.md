# Tape

**English** · [Français](README.fr.md)

Tape is a personal, cross-platform music player built around a local library I actually own and can sync across my devices.

I’m building Tape for a simpler purpose than a mass-market streaming service. I want to

- import my audio files once
- access my library on several devices
- choose which tracks to download on each device
- keep the interface fast, simple and clean

## Try it

- **Linux (x86_64, Wayland)**:
  ```sh
  curl -fsSL https://gitlab.com/timete_OS/tape/-/raw/main/website/install.sh | sh
  ```
- **iOS**: [TestFlight beta](https://testflight.apple.com/join/x7BkBg4X)

## The story

I started listening to music on an old iPod of my dad’s. A first-generation iPod shuffle with 512 MB of storage, enough for about 300 songs back then. To choose what went on it, I had to sync it from the family iMac. I had my own playlist that I kept updating as I explored the computer’s main music library.

Over the years, I went through a few devices before I got my first phone. A Samsung Galaxy Trend Lite, a horrible single-core CPU, 512 MB of RAM. Pure misery. To keep my music in sync, I switched to Google Play Music. It was brilliant. You could upload your own audio files and Google would host them for free, so you could get to them on all your devices.

Years go by. Google Play Music dies. I have an iPhone and I’m back to using iTunes to sync my music. I run Linux on my computer, so once again I have to wait until I’m back at the family iMac to add songs to my phone. And iTunes is absolute garbage at syncing. Everything barely works and feels half-baked. You can tell the paid streaming service takes priority.

Years go by and I’m sick of it. Sick of putting up with Apple’s ugly, illegible, inconsistent UI, sick of iTunes bugs and sick of having to use macOS as the platform turns into a permanent circus designed for people who don’t like using a computer.

Years go by and science, venture capital and the nerds on Twitter give us demigods who can tirelessly write better code than I ever will. For €42 a month (Codex + Claude + Antigravity), I can build the software I’ve been missing. The fact that this technology is real fills me with joy and wonder and makes me want to shoot Luddites.

## Product

Tape follows a few simple principles.

- You own your library.
- Metadata syncs across your devices.
- You choose which audio files to download on each device.
- Tags are the only way to organize music.

Playlists are a subset of tags. They have no separate representation in the data model.

### Example tags

- `espada`
- `❤️ ;)`
- `^= positively happy`
- `download-phone`
- `♧ promenade au parc`
- `🥦brocolis`

**The trouble with tags.** If each tag defines its own track order, which order should we use for the union or intersection of several tags?

## Architecture

Each device runs a single binary containing the interface, the audio player and the `catalog node`.

The `catalog node` maintains the local music catalog, applies operations, materializes the current state and replicates it over the network when a connection is available.

The project is a Rust workspace. The [architecture decisions](docs/decisions/README.md) cover the [operation log, its SQL projection and the replication protocol](docs/decisions/0001-operation-log-and-replication.md) and the [crate layout](docs/decisions/0002-crate-layout.md).

### Building Tape

The Rust toolchain is pinned in `rust-toolchain.toml`. Rustup installs it when you run Cargo. On Ubuntu, install the native dependencies, check the workspace and run the tests.

```sh
sudo apt-get install build-essential pkg-config libclang-dev libasound2-dev \
  libxkbcommon-dev libfontconfig-dev libwayland-dev libssl-dev libzstd-dev
cargo check --workspace --all-targets --locked
cargo test --workspace --locked
```

Linux requires a Wayland session. GPUI and its platform backend are pinned to the same Zed revision.

See also the instructions for [mobile apps](apps/mobile/README.md), [desktop UI tests](e2e/README.md) and [GitLab builds](ci/README.md).

## Roadmap

- [x] Music playback
- [x] Sync between devices
- [x] Background downloads on mobile
- [x] Listening stats
- [x] Cool scrollbar
- [x] Good library editing tool
- [x] AirPlay 1
- [x] Fast scrolling on the 2014 Galaxy A3 (quad-core Snapdragon 410, 1.2 GHz, 1.5 GB of RAM)
- [x] Better mobile gestures (still not great)
- [ ] Make track switching fast on the A3
- [x] Correct onboarding information
- [ ] Agent-driven tests
- [x] Artist images
- [x] Volume normalization (done per album, which isn’t ideal)
- [x] (Minimal) Lyrics support
- [x] Accurate sync indicators (pairing, syncing, last synced, failed)
- [x] Drag and drop files for both import and export
- [ ] Distribution (installation and updates)
- [ ] Basic telemetry and bug reports
- [ ] Replace the automatic “The” sorting hack with a Library care rule that suggests a real sort name (e.g. `Cure, The` for The Cure), exported like any other metadata

### After release

- [ ] Remote control
- [ ] better tracklist autoscroll (on both mobile and desktop)
- [ ] Fix the playing order when we "play next" on a tag (should depend on the view)
- [ ] add the origin on the tracklist (I get what I mean here)
- [ ] Explain in the stats panel how counts and listening times are computed
- [ ] Save playback position in the local database (useful on mobile, where the OS can be a bit quick on the trigger and kill the app after a short pause)
- [ ] Sort out the mess in Settings
- [ ] Rework the home screen
- [ ] Theme customization
- [ ] Mini-player
- [ ] Replace JSON serialization between Rust and JS with a JSI bridge
- [ ] Switch libraries
- [ ] AirPlay on Android (kind of tricky since it has to run in the background)
- [ ] Headless version for NAS devices (if GPUI compiles for the web, this should be easy)
- [ ] Automatic lyrics import (or generation by a tiny neural network?)
- [ ] Rename the library
- [ ] Automatically resume downloads when a device comes back by getting its new address and fresh tickets after a restart
- [ ] Lots of languages

## Things I’ll never do

- [ ] SD card support on Android
- [ ] “Liquid Glass” UI

## Things I’d like to do but probably never will

- [ ] Bandcamp integration
- [ ] Google Cast? Does it still exist?
- [ ] Rewrite in Bend
- [ ] Remove GPUI and compile directly to Xe, gfx and agx
- [ ] Send tracks to another library (“I made you a playlist. Let me come over so I can connect to your Wi-Fi and send it to you 👉👈”)
