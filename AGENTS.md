# Tape — where to look

This file contains mandatory development policy and pointers to project information.
Keep implementation and architecture details in the linked documents.

## Mandatory development policy: no legacy support

Tape is in development. **Do not preserve backward compatibility with development
versions.** Prioritize the simplest, most maintainable current design.

- Do not add migrations, compatibility shims, legacy adapters, fallback code for
  old formats/APIs, or deprecated parallel implementations.
- Breaking schema, protocol, internal API and file-format changes are acceptable.
  Existing development libraries may require recreation; do not add code to keep
  them working or ask for permission solely to preserve them.
- Remove obsolete code when replacing it. Update callers and tests to the current
  design instead of retaining old behavior.
- Compatibility is required only if the user explicitly requests it for a task.
- This policy does not authorize deleting user files or overwriting imported or
  exported audio. Keep normal file safety and current-format validation.

## Where to look

| You need | Read |
|---|---|
| The crate map and who may depend on whom | `docs/decisions/0002-crate-layout.md`, "Layout" section |
| Why something works the way it does | `docs/decisions/README.md` (index, one ADR per subject) |
| What one crate does | its `README.md`, then the `//!` docs at the top of its files, where there are some |
| Crate names and paths | root `Cargo.toml`, `[workspace.dependencies]` |
| Build and test commands (desktop) | root `README.md`, "Building Tape" |
| Mobile build, run and debugging | `apps/mobile/README.md`, `apps/mobile/native/README.md` |
| Cloud infrastructure (OpenTofu, AWS): bug-report endpoint | `infra/README.md` |

## What not to read

- Tests, to learn how the code works: `tests/` folders, `tests.rs` files and
  `#[cfg(test)]` modules. Open them only to change or add a test.
- `experiments/search-eval`: an experiment with its own workspace. The app does not
  use it. Leave it alone unless the task is about it.
- `apps/mobile/.agents/`: vendored Expo skills, not project code.
- Build output: `target/`, any `build/` folder, `node_modules/`. Git ignores
  them, `find` and `grep -r` do not; use `git ls-files` and `git grep`.
