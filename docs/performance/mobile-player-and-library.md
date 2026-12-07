# Mobile player, tracklist and library profiling — 2026-12-01

## Result

Three operations were profiled on iOS: opening the player, opening the
tracklist, and scrolling the library's track listing.

- **Tracklist:** it stuttered as it faded in. It was built from scratch on each
  opening. That is fixed here: it is now drawn once Now playing has landed,
  unseen, and stays.
- **Player:** opening it is smooth. Once it has landed, its full covers are
  downscaled on the main thread. That is a lesser finding and is not fixed.
- **Library scroll:** it keeps the JavaScript thread busy, at about 45–50% on
  the simulator. The cost grows with the listing's length. Its cause is not
  found, and nothing is changed for it.

## Setup

**Phone:** BatPhone, an iPhone 13 mini on iOS 27.2.1, ran a Release build.
Instruments recorded it through `xctrace` with the Animation Hitches template
plus Time Profiler, while a person performed the gestures.

**Simulator:** an iPhone 17 simulator on iOS 27.2 ran Release builds. Time
Profiler recorded it while `idb` performed the gestures, so runs repeat
exactly. One run also used a Debug build served by Metro: React Native
DevTools recorded a performance trace and a React profile there.

The simulator runs on the Mac's CPU. Its absolute numbers are lower than the
phone's; only before/after comparisons on the same target are meaningful.

## Tracklist

On the phone, each opening of the tracklist held the main thread for 45–65 ms.
It came in two parts:

- **First:** about 50–60 ms of JavaScript rendered the `Tracklist`. About
  30 ms of mounting followed (`RCTMountingManager performTransaction`). This
  ran during the 120 ms fade, which lost most of its frames.
- **About 300 ms later:** images were decoded and downscaled (see the
  player). This was in the same recording, because the player was opened too.

`app/now-playing.tsx` mounted the `Tracklist` when it was asked for and
unmounted it once its fade-out ended. Every opening rebuilt the list, its rows
and their gestures.

### Fix

- **`NowPlaying` reports `onLanded`:** that is when its growth ends. The
  screen then mounts the `Tracklist`, at opacity 0 and without touches. It
  stays mounted.
- **The fade waits for its first layout:** this applies when the tracklist is
  asked for before it is drawn, so the fade does not run while it mounts.
- **The `Tracklist` takes `shown`:** shown again, it scrolls to the current
  track, as a fresh mount did. Put away, it drops its actions sheet and closes
  one of its own rows left open on its buttons (`closeSwipedRow`). Unseen, it
  asks for no page, and the page follows the current track again, which Now
  playing's neighbouring covers read.

The simulator measured six open/close cycles of the tracklist under Time
Profiler:

| | Main-thread bursts per opening |
| --- | --- |
| Before | 26–30 ms (mount transactions) |
| After | none above 4 ms |

The phone build with the fix is installed. It has not been measured with
Instruments yet.

## Player

Opening the player is smooth on the phone and on the simulator. Once it has
landed, `NowPlaying` loads the covers: the current one and its two
neighbours. Each is the smallest thumbnail (32 to 1024 px, on the shorter
side) that covers the drawn size in pixels (`artworkUri`). That does not
avoid the original on most phones: a 390 dp cover at 3x asks for 1170 px,
more than the largest thumbnail, so the original is still loaded for the
current cover and its neighbours there. The thumbnails only help smaller
covers (a 390 dp cover at 2x gets the 1024 file). The measurements below
were taken with the originals, which expo-image downscales to the screen's
width on the main thread
(`ImageView.processImage` → `resize(image:toSize:scale:)`):

- **On the simulator:** three bursts of about 10 ms.
- **On the phone:** about 34 ms, followed by JPEG decoding at commit
  (`CA::Render::prepare_image`).

The thumbnails have not been measured.

The tracklist rows are 40 pt, so they use the smallest thumbnail that covers
40 pt in pixels: 128 px at 2x and at 3x (120 px). The file is slightly
larger than the drawn size, so the image is downscaled a little there.

## Library scroll

A Release build on the simulator was measured over 14 s of scripted flings in
Library → Tracks. JavaScript-thread and main-thread samples are shown as a
share of wall time:

| Variant | JS thread | Main thread |
| --- | --- | --- |
| As is | 45–50% | 11–15% |
| Rows without `TrackSwipe` | 45% | 11% |
| Every row an empty placeholder | 45% | 7% |
| Listing cut to its first 800 rows | 31% | 17% |
| `SwipeRow` reset skipped for rows at rest | 50% | 15% |

The run-to-run noise is about ±5 points. In practice:

- **Row content is not the cost.** Empty rows cost the same as real ones.
- **The listing's length is.** The cost grows with the number of rows the
  list holds, placeholders included, through FlashList and the `ScrollView` it
  renders.
- **The Rust core is idle** during the scroll (`tokio-rt-worker` near zero).
  Page loads (`setRange`) are not the cost either. Changing when they are
  asked for made no difference, and that change is not kept.
- **The main thread stays light.** The scroll itself is native.

The DevTools trace and the React profile came from a Debug build with a dev
bundle (`dev=true`). Development-only work dominates them: `logComponentRender`,
performance-track measures and LogBox. They show these points:

- **FlashList and its `ScrollView` re-render often:** about 7 times a second
  while scrolling, with 145 `RecyclerView` renders and 435 `ScrollView`
  renders in 21 s.
- **RN's `Animated.ScrollView` walks its props on each render:**
  `AnimatedProps` → `flatAnimatedNodes`. That is FlashList's internal scroll
  component.
- **`SwipeRow` resets each recycled row:** its reset effect runs for every row
  given another track, with `cancelAnimation` and four shared-value writes,
  each a `scheduleOnUI`. That cost about 500 ms of the dev trace. Skipping it
  for rows at rest made no measurable difference in Release, so it is
  unchanged.

Whether this load shows on the phone is not established. The scroll is
native, and a busy JavaScript thread shows as rows filled late in a fast
fling, if at all. The next step is to check that on the phone. If it shows,
look at how often FlashList re-renders while scrolling and at what each
render costs, against the listing's length.

## Other observations

- **Bonjour discovery:** `tape-discovery` calls `getifaddrs` every 5 s,
  about 22 ms each time.
- **Device sync:** `tape_app::devices::sync` runs SQLite queries about every
  14 s, about 100 ms each time. Neither runs on the UI threads.
- **Profiling tools:**
  - `xctrace --launch` on the phone sometimes left the app killed and the
    recording unfinished. Attaching to a running process with `--attach` did
    not.
  - `xctrace` attaches to a simulator app by name (`--attach Tape`), not by
    host pid.
  - Exporting a long DevTools performance trace ran out of memory. Keep
    recordings to a few seconds.
