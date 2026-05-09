# `tape-app` refactor

Goal: make `tape-app` the reusable application layer shared by desktop and mobile.

Platform apps in `apps/` should stay thin. They should only:
- instantiate `TapeApp` with the right platform-specific components
- start the app/runtime
- connect the UI to the app

They should mostly import:
- shared domain types from `tape-core`
- `TapeApp` from `tape-app`

## Target structure

```text
crates/tape-app/
├── Cargo.toml
├── README.md
└── src
    ├── api/
    │   ├── commands.rs
    │   └── subscriptions.rs
    ├── controllers/
    ├── view_models/
    ├── components.rs
    ├── app.rs
    └── lib.rs
```

## Responsibilities

- `app.rs`
  - defines `TapeApp`, the main public entry point of the crate
  - owns startup/runtime orchestration
  - exposes the public app API

- `api/commands.rs`
  - lists the public commands clients can send to the app
  - stays thin, no business logic except very small wrappers

- `api/subscriptions.rs`
  - lists the public signals/view surfaces clients can subscribe to
  - exposes typed subscriptions, not a generic event bus

- `controllers/`
  - internal application logic
  - command handling, event handling, projections, publication

- `view_models/`
  - UI-facing view models
  - one file per view model when possible
  - includes `DirtyView` / `View` definitions
  - `DirtyView` should be a const bitset over a fixed set of views

- `components.rs`
  - defines the app-level interfaces required by `TapeApp`
  - these are the dependencies injected at construction time
  - keep subsystem-specific traits in their own crates when they are true subsystem APIs
  - keep app-oriented dependency traits here when they define what `TapeApp` needs from the outside world

## Notes

- `tape-app` should expose a clear reusable boundary for both desktop and mobile.
- The UI should depend on the public app API, not on controller internals.
- Subscriptions are fixed typed surfaces (`player`, `library`, etc.), not dynamic topics.
