use std::future::Future;
use std::sync::{Arc, Mutex, Once};

use std::time::{Duration, Instant};
use tokio::runtime::{Handle, RuntimeFlavor};
use tokio::sync::{mpsc, watch};
use tokio::task::AbortHandle;

use crate::AppError;
use crate::commands::{RuntimeCommand, SessionCommand};
use crate::tape::Session;

#[derive(Clone)]
pub(crate) struct RuntimeNode<V> {
    name: &'static str,
    tx: watch::Sender<V>,
}

impl<V: Clone> RuntimeNode<V> {
    pub(crate) fn named(name: &'static str, initial: V) -> Self {
        let (tx, _) = watch::channel(initial);
        eprintln!("[tape-app] runtime node created name={name}");
        Self { name, tx }
    }

    pub(crate) fn current(&self) -> V {
        self.tx.borrow().clone()
    }

    /// Run `f` on the current value while holding the channel's read lock.
    /// Writers to this node wait until `f` returns.
    pub(crate) fn read<R>(&self, f: impl FnOnce(&V) -> R) -> R {
        f(&self.tx.borrow())
    }

    pub(crate) fn view_node(&self) -> ViewNode<V> {
        ViewNode {
            view: self.current(),
            updates: self.tx.subscribe(),
        }
    }

    /// Unconditionally replace the value and notify subscribers.
    ///
    /// Only for values that cannot be compared (the root `TapeState`); view
    /// models should use [`RuntimeNode::publish`] so no-op writes are dropped.
    pub(crate) fn replace(&self, next: V) {
        eprintln!("[tape-app] runtime node replaced name={}", self.name);
        self.tx.send_replace(next);
    }
}

impl<V: Clone + PartialEq> RuntimeNode<V> {
    /// Publish `next`, notifying subscribers only if it differs from the
    /// current value.
    pub(crate) fn publish(&self, next: V) {
        let changed = self.tx.send_if_modified(|current| {
            if *current == next {
                false
            } else {
                *current = next;
                true
            }
        });
        if changed {
            eprintln!("[tape-app] runtime node published name={}", self.name);
        }
    }

    /// Atomically mutate the current value in place, notifying subscribers
    /// only if the mutation actually changed it.
    ///
    /// Use this instead of `current()` + `publish()` whenever the new value is
    /// derived from the old one: the closure runs while the channel's write
    /// lock is held, so concurrent writers cannot overwrite each other's
    /// changes.
    pub(crate) fn update(&self, f: impl FnOnce(&mut V)) {
        let changed = self.tx.send_if_modified(|current| {
            let before = current.clone();
            f(current);
            *current != before
        });
        if changed {
            eprintln!("[tape-app] runtime node updated name={}", self.name);
        }
    }
}

pub(crate) const CLOSE_TIMEOUT: Duration = Duration::from_secs(3);

pub(crate) fn close_deadline() -> Instant {
    Instant::now() + CLOSE_TIMEOUT
}

/// Keep a synchronous close from blocking a worker needed by commands or
/// accounting. All waits use the same absolute close deadline.
fn blocking<T>(wait: impl FnOnce() -> T) -> T {
    if Handle::try_current()
        .is_ok_and(|handle| handle.runtime_flavor() == RuntimeFlavor::MultiThread)
    {
        tokio::task::block_in_place(wait)
    } else {
        wait()
    }
}

pub(crate) async fn bounded_drain(deadline: Instant, drain: impl Future<Output = bool>) -> bool {
    match tokio::time::timeout_at(deadline.into(), drain).await {
        Ok(successful) => successful,
        Err(_) => {
            eprintln!("[tape-app] close deadline reached while draining playback accounting");
            false
        }
    }
}

pub(crate) fn run_on_runtime(
    runtime: &Handle,
    deadline: Instant,
    future: impl Future<Output = bool> + Send + 'static,
) -> bool {
    let (done, finished) = std::sync::mpsc::channel();
    runtime.spawn(async move {
        let _ = done.send(future.await);
    });
    blocking(
        || match finished.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok(successful) => successful,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                eprintln!("[tape-app] overall close deadline reached before shutdown completed");
                false
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                eprintln!("[tape-app] shutdown task was cancelled before completion");
                false
            }
        },
    )
}

#[cfg(test)]
pub(crate) fn drain_before_abort(
    runtime: &Handle,
    drain: impl Future<Output = ()> + Send + 'static,
) -> bool {
    let deadline = close_deadline();
    run_on_runtime(runtime, deadline, async move {
        bounded_drain(deadline, async move {
            drain.await;
            true
        })
        .await
    })
}

/// Long-lived background tasks that belong to one app session (e.g. the
/// playback ticker of an open library). They are aborted when the session ends
/// so they cannot keep publishing into a state that is no longer displayed.
///
/// One-shot jobs that should run to completion even after a transition
/// (imports, creating a library, which performs the transition itself)
/// are deliberately *not* registered here.
pub(crate) struct SessionTasks {
    inner: Mutex<SessionTasksInner>,
    shutdown: Once,
    finished: watch::Sender<bool>,
}

impl Default for SessionTasks {
    fn default() -> Self {
        Self {
            inner: Mutex::new(SessionTasksInner::default()),
            shutdown: Once::new(),
            finished: watch::channel(false).0,
        }
    }
}

#[derive(Default)]
struct SessionTasksInner {
    closed: bool,
    handles: Vec<AbortHandle>,
}

impl SessionTasks {
    pub(crate) fn spawn<F>(&self, runtime: &Handle, future: F)
    where
        F: Future<Output = ()> + Send + 'static,
    {
        let handle = runtime.spawn(future).abort_handle();
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if inner.closed {
            handle.abort();
        } else {
            inner.handles.retain(|handle| !handle.is_finished());
            inner.handles.push(handle);
        }
    }

    /// The drain runs independently of callers waiting for it. A caller's
    /// deadline never cancels another caller's healthy drain.
    pub(crate) fn start_shutdown(
        self: &Arc<Self>,
        runtime: &Handle,
        drain: impl Future<Output = bool> + Send + 'static,
    ) -> watch::Receiver<bool> {
        self.shutdown.call_once(|| {
            let tasks = self.clone();
            runtime.spawn(async move {
                let _ = drain.await;
                tasks.abort_all();
                tasks.finished.send_replace(true);
            });
        });
        self.finished.subscribe()
    }

    pub(crate) fn is_finished(&self) -> bool {
        *self.finished.borrow()
    }

    #[cfg(test)]
    pub(crate) fn shutdown(
        self: &Arc<Self>,
        runtime: &Handle,
        deadline: Instant,
        drain: impl Future<Output = bool> + Send + 'static,
    ) {
        let finished = self.start_shutdown(runtime, drain);
        run_on_runtime(runtime, deadline, wait_for_shutdown(vec![finished]));
    }

    /// Call only after graceful accounting has drained (or timed out).
    fn abort_all(&self) {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner.closed = true;
        for handle in inner.handles.drain(..) {
            handle.abort();
        }
    }
}

pub(crate) async fn wait_for_shutdown(completions: Vec<watch::Receiver<bool>>) -> bool {
    let mut successful = true;
    for mut finished in completions {
        if finished.wait_for(|done| *done).await.is_err() {
            eprintln!("[tape-app] session shutdown was cancelled before completion");
            successful = false;
        }
    }
    successful
}

#[derive(Clone)]
pub struct ViewNode<V> {
    pub view: V,
    pub updates: watch::Receiver<V>,
}

/// Sends commands for one specific app session.
///
/// A sender is bound to the session (generation) it was created for. Once the
/// app transitions to another session, even one with the same mode, dispatch
/// fails, and anything already queued for the old session is discarded by the
/// controller instead of being applied to the new state.
pub struct CommandSender<C> {
    tx: mpsc::UnboundedSender<SessionCommand>,
    session: watch::Receiver<Session>,
    generation: u64,
    map: fn(C) -> RuntimeCommand,
}

impl<C> Clone for CommandSender<C> {
    fn clone(&self) -> Self {
        Self {
            tx: self.tx.clone(),
            session: self.session.clone(),
            generation: self.generation,
            map: self.map,
        }
    }
}

impl<C> CommandSender<C> {
    pub(crate) fn new(
        tx: mpsc::UnboundedSender<SessionCommand>,
        session: watch::Receiver<Session>,
        generation: u64,
        map: fn(C) -> RuntimeCommand,
    ) -> Self {
        Self {
            tx,
            session,
            generation,
            map,
        }
    }

    pub fn dispatch(&self, command: C) -> Result<(), AppError> {
        if self.session.borrow().generation != self.generation {
            return Err(AppError::new(
                "command is no longer valid for the active app session",
            ));
        }

        self.tx
            .send(SessionCommand {
                generation: self.generation,
                command: (self.map)(command),
            })
            .map_err(|_| AppError::new("application controller is no longer running"))
    }
}

pub struct CommandView<C, V> {
    pub commands: CommandSender<C>,
    pub views: V,
}

impl<C, V: Clone> Clone for CommandView<C, V> {
    fn clone(&self) -> Self {
        Self {
            commands: self.commands.clone(),
            views: self.views.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{RuntimeNode, SessionTasks};

    #[test]
    fn aborting_session_tasks_stops_them_and_later_spawns() {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .unwrap();
        let tasks = SessionTasks::default();

        let (running_tx, running_rx) = tokio::sync::oneshot::channel::<()>();
        tasks.spawn(runtime.handle(), async move {
            let _keep_alive = running_tx;
            std::future::pending::<()>().await;
        });
        tasks.abort_all();
        // The sender is dropped when the aborted task is dropped.
        assert!(runtime.block_on(running_rx).is_err());

        let (late_tx, late_rx) = tokio::sync::oneshot::channel::<()>();
        tasks.spawn(runtime.handle(), async move {
            let _keep_alive = late_tx;
            std::future::pending::<()>().await;
        });
        assert!(runtime.block_on(late_rx).is_err());
    }

    #[test]
    fn concurrent_updates_are_not_lost() {
        let node = RuntimeNode::named("test.counter", 0_u64);
        let threads: Vec<_> = (0..8)
            .map(|_| {
                let node = node.clone();
                std::thread::spawn(move || {
                    for _ in 0..500 {
                        node.update(|value| *value += 1);
                    }
                })
            })
            .collect();
        for thread in threads {
            thread.join().unwrap();
        }
        assert_eq!(node.current(), 8 * 500);
    }

    #[test]
    fn unchanged_values_do_not_notify_subscribers() {
        let node = RuntimeNode::named("test.dedupe", String::from("a"));
        let updates = node.view_node().updates;

        node.publish(String::from("a"));
        node.update(|value| value.make_ascii_lowercase());
        assert!(!updates.has_changed().unwrap());

        node.publish(String::from("b"));
        assert!(updates.has_changed().unwrap());
    }
}
