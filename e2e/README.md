# Tape desktop scenarios

Each run starts one or two fresh Tape desktops. A vision model chooses actions
from screenshots and natural-language goals. A saved trace can exercise the
same flow again without a model. Neither mode reads the app database.

## Run locally

Use Linux with a local Docker daemon, uv, FFmpeg and the [desktop build
dependencies](../README.md#vue-densemble). The image uses Ubuntu 26.10, Sway,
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

## Run with a vision model

Set OPENROUTER_API_KEY in the environment or in e2e/.env. Live runs send
screenshots, goal text and recent actions to OpenRouter and the selected
provider. These can include music metadata and temporary pairing codes.
Use disposable libraries and synthetic fixtures. Live model calls incur cost.

```sh
fixtures=$(./fixtures.sh)
uv run --locked e2e --fixtures "$fixtures" scenarios/care.yaml
uv run --locked e2e --fixtures "$fixtures" scenarios/*.yaml
```

The first command generates short tones in a new directory under artifacts.
The runner mounts that directory read-only at /testdata. The GTK folder
chooser has a Tape fixtures bookmark. Without --fixtures, the runner uses
the repository's testdata folder. The simple_track scenarios also work with
the local Hyper-Ballad and Dive samples. The generated credits and catalog
folders are required for their respective scenarios.

Each scenario and model combination gets fresh containers. The default model
is meta/muse-ember. Repeat --model to compare providers. The suite validates
all files before starting, continues after individual failures and exits
nonzero if any goal fails or a run errors. A report_bug action records
evidence and lets the agent continue, so check bug_reports even on a pass.

| Scenario | What to verify |
| --- | --- |
| import | Cancel, import, repeat import and search with no results |
| tags | Tag from Tracks, remove membership, cancel and confirm deletion |
| artists | Add, navigate, rename and remove a second artist |
| care | Move a title guest, preserve Wanderer / Exit and rescan |
| catalog | Sort and scroll 80 tracks, browse album and artist details |
| onboarding | Pair, check both tracks on B, partition and reconnect |
| slow-sync | Pair on a slow link and propagate a tag from B to A |
| concurrent | Merge independent offline changes to one tag |
| metadata-sync | Reconcile offline edits to different fields of one track |
| downloads | Download, filter, disconnect and remove a local copy |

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

The agent can left- or right-click, scroll, type, press keys, wait and switch
between devices. It sees the previous device's screenshot for reference
after switching. Coordinates run from 0 to 999 on each axis. A virtual
pointer keeps Sway's seat active so cursor commands reach Tape. The image
does not provide an audio service.

## Inspect and replay

Each run prints its directory under artifacts. Keep trace.jsonl together with
its PNGs. Use the same fixtures, scenario and 1280×800 layout for replay.

```sh
uv run --locked e2e --fixtures "$fixtures" scenarios/care.yaml \
  --replay artifacts/care-EXAMPLE/trace.jsonl
```

Replay checks the goal, device and network, then waits up to 40 seconds for
each recorded screen. It also checks the final screen of each completed goal.
It tolerates small pixel changes, which can hide small text differences.
It reuses the recorded evidence and cannot independently judge the task.
For pairing, switch from the visible invitation to the joining device and
enter the entire hyphenated code in one action. Replay uses Tesseract to
substitute a fresh code. OCR or layout changes can require a new recording.

report.json records the checkout commit, binary path, model, outcome, network
events, bug reports and transitions. Rebuild after changing commits.
For input actions the runner samples screenshots for up to two seconds.
first_visual_change_ms measures time from dispatch to a significant change,
and visually_stable_ms includes 250 ms of quiet. Missing measurements are
null. These estimates include capture overhead, can miss brief changes and
cannot measure dropped frames. Model, input and capture times are separate.
