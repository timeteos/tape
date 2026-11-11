# Tape — where to look

This file only points to information. Do not add content here that lives elsewhere.

| You need | Read |
|---|---|
| The crate map and who may depend on whom | `docs/decisions/0002-crate-layout.md`, "Layout" section |
| Why something works the way it does | `docs/decisions/README.md` (index, one ADR per subject) |
| What one crate does | its `README.md`, then the `//!` docs at the top of its `lib.rs` |
| Crate names and paths | root `Cargo.toml`, `[workspace.dependencies]` |
| Build and test commands (desktop) | root `README.md`, "Vue d'ensemble" |
| Mobile build, run and debugging | `apps/mobile/README.md`, `apps/mobile/native/README.md` |

The crate tree in the root `README.md` is out of date; ADR 0002 is the reference.

## What not to read

- Tests, to learn how the code works: `tests/` folders, `tests.rs` files and
  `#[cfg(test)]` modules. Open them only to change or add a test.
- `experiments/search-eval`: an experiment with its own workspace. The app does not
  use it. Leave it alone unless the task is about it.
- `apps/mobile/.agents/`: vendored Expo skills, not project code.
- Build output: `target/`, any `build/` folder, `node_modules/`. Git ignores
  them, `find` and `grep -r` do not; use `git ls-files` and `git grep`.
