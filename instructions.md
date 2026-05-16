# Runtime Node Refactor Instructions

## Context

The current public app API has moved toward a mode-specific view tree:

- UI sends intent through `TapeApp::dispatch(AppCommand)`.
- UI reads state through `TapeApp::state() -> AppState`.
- UI watches global mode changes through `TapeApp::mode() -> ViewNode<AppMode>`.
- Active mode state is exposed as `ViewNode<T>` leaves.

This direction is correct, but the internal runtime still stores many raw `watch::Receiver<T>` fields directly on `TapeAppInner`. The next refactor should clean that up without changing the command flow.

## Important Rule

ViewModels are output projections only.

Do not use `watch::Receiver<ViewModel>` inside backend controllers as an internal event bus. If backend logic needs to react to a state change, do it in the controller/service that owns that change, or spawn a task directly from there.

The two flows must stay separate:

```text
UI -> AppCommand -> app/controllers/services
app/controllers/services -> ViewModel -> UI
```

## Target Shape

Keep the public UI node:

```rust
pub struct ViewNode<V> {
    pub view: V,
    pub updates: watch::Receiver<V>,
}
```

Add an internal sender-only runtime node:

```rust
struct RuntimeNode<V> {
    tx: watch::Sender<V>,
}

impl<V: Clone> RuntimeNode<V> {
    fn new(initial: V) -> Self {
        let (tx, _) = watch::channel(initial);
        Self { tx }
    }

    fn view_node(&self) -> ViewNode<V> {
        ViewNode {
            view: self.tx.borrow().clone(),
            updates: self.tx.subscribe(),
        }
    }

    fn publish(&self, next: V) {
        let _ = self.tx.send(next);
    }
}

impl<V: Clone + PartialEq> RuntimeNode<V> {
    fn publish_if_changed(&self, next: V) {
        if *self.tx.borrow() != next {
            let _ = self.tx.send(next);
        }
    }
}
```

`RuntimeNode` should not store a receiver unless a very specific internal subscriber is justified. For this app, assume sender-only is the right default.

## Desired Runtime Grouping

Replace the flat channel fields on `TapeAppInner` with grouped runtime nodes:

```rust
struct TapeAppInner {
    config: TapeAppConfig,
    _runtime: Runtime,
    app: AppRuntime,
}

struct AppRuntime {
    commands: mpsc::UnboundedSender<AppCommand>,
    mode: RuntimeNode<AppMode>,
    status: RuntimeNode<StatusViewModel>,
    replication: RuntimeNode<ReplicationViewModel>,
    home: HomeRuntimeNodes,
}

struct HomeRuntimeNodes {
    root: RuntimeNode<AppViewModel>,
    player: RuntimeNode<Option<PlayerViewModel>>,
    library: RuntimeNode<LibraryViewModel>,
    tracklist: RuntimeNode<TracklistViewModel>,
    search: RuntimeNode<SearchBarViewModel>,
    tags: RuntimeNode<TagsViewModel>,
    library_info: RuntimeNode<LibraryInfoViewModel>,
}
```

The app may still eagerly mount the full runtime at startup. That is intentional. Startup should attempt to construct what is needed, and if something fails, publish `AppMode::Error` and expose the error view to the UI.

Do not lazy-mount `HomeRuntime` just because the app starts in setup. The product requirement is that startup failures become visible as `Error` mode.

## Public Projection

`TapeApp::state()` should project only the active mode:

```rust
pub fn state(&self) -> AppState {
    match self.inner.app.mode.tx.borrow().clone() {
        AppMode::Error => AppState::Error(self.inner.app.status.view_node()),
        AppMode::Setup => AppState::Setup(SetupState {
            replication: self.inner.app.replication.view_node(),
            status: self.inner.app.status.view_node(),
        }),
        AppMode::Home => AppState::Home(HomeState {
            root: self.inner.app.home.root.view_node(),
            player: self.inner.app.home.player.view_node(),
            library: self.inner.app.home.library.view_node(),
            tracklist: self.inner.app.home.tracklist.view_node(),
            search: self.inner.app.home.search.view_node(),
            tags: self.inner.app.home.tags.view_node(),
            status: self.inner.app.status.view_node(),
            replication: self.inner.app.replication.view_node(),
            library_info: self.inner.app.home.library_info.view_node(),
        }),
    }
}
```

The UI should never receive home-only nodes while in `Setup` or `Error`.

## Controller Wiring

`AppController` currently receives individual `watch::Sender<T>` values and stores `last_*` snapshots. Refactor it to receive the grouped runtime nodes or a lightweight publishing handle.

Acceptable intermediate design:

```rust
struct AppPublishers {
    mode: RuntimeNode<AppMode>,
    status: RuntimeNode<StatusViewModel>,
    replication: RuntimeNode<ReplicationViewModel>,
    home: HomeRuntimeNodes,
}
```

Then `publish_if_changed` should call `publish_if_changed` on the relevant node instead of sending directly through raw senders.

Keep the existing dirty-view granularity:

- track scroll publishes `library`
- player tick publishes `player`
- tag edits publish `tags` and affected library data
- setup-to-home transition publishes `mode`
- rare root-level changes may publish `home.root`

Do not rebuild/publish `AppViewModel` on every leaf change.

## Commands

Keep `AppCommand` as the single reviewable write-side enum.

Do not reintroduce one-line `TapeApp` wrappers like:

```rust
TapeApp::toggle_playback()
TapeApp::set_search_query(...)
TapeApp::download_track(...)
```

Adapters may have their own platform-facing methods, but internally they should call:

```rust
app.dispatch(AppCommand::...)
```

## Verification

After the refactor, run:

```sh
cargo fmt --all
cargo check --workspace
cargo test -p tape-app
```

Also check that the desktop setup mode does not render the home/library/player/tag/tracklist surfaces when no library is configured.
