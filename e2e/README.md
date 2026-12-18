# Tape desktop scenarios

Each run starts one or two fresh Tape desktops. A vision model chooses actions
from screenshots and natural-language goals. A saved trace can exercise the
same flow again without a model.

## Test Tape as a user would

**E2E scenarios must remain strictly black-box.** They specify what users can
do and what they should see. We should be able to give agents the task of
rewriting Tape in COBOL and use the unchanged suite to judge whether they
preserved those workflows.

This rule applies to live runs and replay, including how the runner decides
when to act. Use only user-visible evidence to determine readiness and
success. Never depend on Tape's database, files storing internal state,
logs, internal APIs, widget tree or test-only hooks. The harness can set up
fixtures and control the environment, including network and disk faults.

For example, after an import, wait for the expected tracks to appear in the
library. A completion event from the importer cannot tell us whether the user
can see those tracks. A faster implementation should be free to skip every
intermediate progress screen unless the scenario explicitly tests one.

## Run locally

Use Linux with a local Docker daemon, uv, FFmpeg and the [desktop build
dependencies](../README.md#building-tape). The image uses Ubuntu 26.10, Sway,
Pixman and Mesa Lavapipe. The host binary needs compatible libraries and CPU
architecture. No GPU, display socket or published port is required.

From the repository root, build Tape without the frame overlay and prepare
the image. Run the remaining commands from this directory.

```sh
cargo build --locked -p tape --bin tape --no-default-features
docker build -t tape-ui-e2e e2e
cd e2e
uv run --locked e2e --check scenarios/*.yaml
uv run --locked ty check
TAPE_DOCKER_TEST=1 uv run --locked python -m unittest discover -s tests
```

These checks work without an API key. The Docker test drives a real library
creation, checks screen text with Tesseract, switches devices, changes network
conditions and replays the recording. Omit TAPE_DOCKER_TEST for unit tests
only. Use BIN for the Docker test or --binary for the CLI to override the
debug executable.

## Replay in CI

After building the desktop binary and Docker image above, run from e2e:

```sh
uv run --locked e2e-test
```

This runs every ZIP in recordings on fresh desktops, generates synthetic
fixtures once, and exits nonzero for an empty suite, a broken recording or
any failed replay. It never loads .env or contacts a model. For one test,
pass its path, e.g. `uv run e2e-test recordings/browse-meta-muse-ember-1.1.zip`.
Pass --binary or --fixtures to override the defaults.

A successful live run with no bug reports replaces the ZIP for that scenario
and model. Each ZIP contains the expanded scenario, actions and grayscale crops
from 320×200 screenshots. It needs neither the original YAML nor the run
directory. Review the screenshots and evidence under artifacts, replay the
ZIP, then commit the ZIP to make that case available in CI. Treat recordings
as test code. They can include typed text and screenshots of the test library.

## Run with a vision model

Set OPENROUTER_API_KEY in the environment or in e2e/.env. Live runs send
screenshots, goal text and recent actions to OpenRouter and the selected
provider. These can include music metadata and temporary pairing codes.
Use disposable libraries and synthetic fixtures. Live runs are billed by OpenRouter.

```sh
uv run --locked e2e scenarios/browse.yaml
uv run --locked e2e scenarios/*.yaml
```

Both commands generate test tones with FFmpeg using fixtures.sh for synthetic
scenarios, or copy the repository's `testdata/` directory when a scenario sets
`fixtures: testdata`. Either way the fixtures live in a fresh ignored artifacts
directory, mounted read-only at `/testdata` via the Tape fixtures bookmark. Every
fixture file and folder is dated 1 January 2001, because the file chooser shows
modification times relative to today and a checkout or generation date would
otherwise change the recorded screens.
No external music collection is needed. Some regression cases use real song titles
and metadata. All audio comes from synthesized tones or silence.

The simple_track folder contains two samples, credits has three guest-credit
cases and catalog has 80 distinct albums. The volumes folder adds 24 tracks
in three subfolders with repeated titles, track numbers, varying durations,
Unicode artist names and mixed FLAC and MP3 files. Keep the fixture layout
stable because the file chooser is part of the recording. To reuse a custom
fixture directory, pass the same --fixtures path during recording and replay.

Each scenario and model combination gets fresh containers. The default model
is `meta/muse-ember-1.1` (paid). Repeat --model to compare providers. The suite validates
all files before starting, continues after individual failures and exits
nonzero if any goal fails or a run errors. A report_bug action records
evidence and lets the agent continue, so check bug_reports even on a pass.

See also the [28 additional single-device workflows](scenarios/single.md) and
[16 additional two-device workflows](scenarios/sync.md).

| Scenario | What to verify |
| --- | --- |
| theme | Switch between dark and light themes across Settings visits |
| browse | Check artist and album detail views and return to Tracks |
| volumes | Import nested albums and distinguish repeated track titles |
| import | Cancel, import, repeat import and search with no results |
| tags | Tag from Tracks, remove membership, cancel and confirm deletion |
| artists | Add, navigate, rename and remove a second artist |
| care | Move a title guest, preserve Wanderer / Exit and rescan |
| catalog | Sort and scroll 80 tracks, browse album and artist details |
| onboarding | Pair, check both tracks on B, partition, reconnect and sync tag edits back to A |
| slow-sync | Pair on a slow link and propagate a tag from B to A |
| concurrent | Merge independent offline changes to one tag |
| metadata-sync | Reconcile offline edits to different fields of one track |
| downloads | Download, filter, disconnect and remove a local copy |
| testdata-tags-import | Import `.m3u8` tags with images and descriptions, deduplicate exact duplicates across tags and verify 4000×4000 artwork |
| testdata-albums-artwork | Import full albums with shared folder covers and ignored `.pdf`, verify 3000×3000 covers and detect FLAC/MP3 duplicates in Library care |

## Fault injection

Rebuild the Docker image after pulling changes to session.sh. Run the fault
cases with `uv run --locked e2e scenarios/fault-*.yaml`. For an offline
disk-full regression, use
`uv run --locked e2e-test recordings/fault-full-import-meta-muse-ember-1.1.zip`.

| Scenario | Failure and recovery |
| --- | --- |
| fault-full-import | Fill the media volume, check both errors and an empty catalog, free space and retry |
| fault-full-existing | Fail a second import while preserving existing files and tag membership |
| fault-full-download | Run out of space on the receiving device and retry just one download |
| fault-lossy-pair | Pair over an unreliable link and check membership after recovery |
| fault-lossy-bulk | Reconcile an 80-track import with an offline edit |
| fault-lossy-transfer | Interrupt an album download and verify all eight local files after recovery |
| fault-flapping-sync | Alternate partition, packet loss and slow service across repeated tag edits |

Use `disk: full` on a goal to fill a dedicated 32 MiB tmpfs on that
goal's device. It stays full until `disk: normal` on the same device.
Only audio and artwork use this mount. The database, source fixtures and
other desktop stay independent. The runner checks the mount and available
blocks before continuing. This does not simulate a full database volume.

The `unreliable` network profile applies 120 ms delay with 90 ms jitter,
8% packet loss with 25% correlation and 1% duplication to each direction.
The schedule replays, but individual packet drops are random. Network
changes happen at goal boundaries. A fast transfer can finish before a
partition, so inspect the local count before claiming an interrupted transfer.

## Write a scenario

Each item in goals is an inline goal or the name of a goal in the sibling
steps.yml. Specify an optional fixture directory for preflight checks.
The action limit applies separately to each goal. Use observable outcomes
and describe the task independently of screen coordinates.

```yaml
devices: [a, b]
max_steps: 30
goals:
  - create
  - import
  - pair
  - verify_b
  - device: b
    network: partition
    task: Check that both titles are still visible. Leave the library unchanged.
```

A single desktop runs offline. Two desktops share a private Docker bridge
with sync enabled. The runner uses tc netem inside each network namespace,
which requires NET_ADMIN on those containers and host kernel support.
A scheduled profile persists until the next change. Partition drops all
traffic in both directions. Slow sets 2 Mbit/s, 100 ms delay and 1% loss per
direction. Normal removes shaping. If no profile is scheduled, the agent can
change it on a two-device run.

The live agent uses PydanticAI to send screenshots to OpenRouter and
validate one action per decision. It can left- or right-click, scroll, type,
press keys, wait, assert visible evidence and switch between devices. After
switching, it sees the previous device's screenshot for reference. Pointer
coordinates run from 0 to 999 on each axis. A virtual
pointer keeps Sway's seat active so cursor commands reach Tape. The image
does not provide an audio service.

## Visual checkpoints

Every action except `wait` requires the agent to select a rectangular region
of the current screenshot. Use normalized coordinates with inclusive left
and top edges and exclusive right and bottom edges up to 1000. For
example, an agent could record a visible track count before navigating away.

```json
{
  "kind": "assert_visible",
  "description": "The Tracks header shows 80 tracks",
  "region": {"left": 190, "top": 45, "right": 430, "bottom": 110}
}
```

- For inputs, frame enough context to recognize the intended target and
  distinguish a ready control from a disabled one. Click and scroll regions
  must contain the pointer. For typing, include the focused field.
- For `assert_visible` and `done`, frame the evidence itself. Use separate
  assertions for evidence in different areas. A `done` action checks the
  frame the agent judged, with no second checkpoint after the decision.
- Exclude unrelated motion such as playback time and progress bars. When a
  result is pending, use `wait` to observe again. The full trace retains those
  observations. Both raw trace replay and ZIP replay skip waits entirely.

## Inspect and replay

Each run prints its directory under artifacts. Keep trace.jsonl together with
its PNGs. Use the same fixtures, scenario and 1280×800 layout for replay.

```sh
uv run --locked e2e scenarios/care.yaml \
  --replay artifacts/care-EXAMPLE/trace.jsonl
```

Replay checks the goal, device and network, then waits up to two minutes for
the selected region to match before dispatching each action. On timeout,
inspect expected.png, actual.png, diff.png and the full timeout.png in the
run directory. Matching tolerates small pixel changes, which can hide small
text differences. Replay reuses the recorded evidence and cannot independently
judge the task.
For pairing, switch from the visible invitation to the joining device and
enter the entire hyphenated code in one action. Replay uses Tesseract to
substitute a fresh code. OCR or layout changes can require a new recording.

report.json records the checkout commit, binary path, model, outcome, network
events, bug reports and transitions. Rebuild after changing commits.
For input actions the runner samples screenshots for up to two seconds.
first_visual_change_ms measures time from dispatch to a significant change,
and visually_stable_ms includes 250 ms of quiet. Missing measurements are
null. These estimates include capture overhead, can miss brief changes and
cannot measure dropped frames. They do not determine readiness.
Model, input and capture times are separate.
