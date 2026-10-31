use tokio::sync::{mpsc, watch};

use crate::AppError;
use crate::commands::RuntimeCommand;
use crate::tape::{TapeMode, TapeState};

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

#[derive(Clone)]
pub struct ViewNode<V> {
    pub view: V,
    pub updates: watch::Receiver<V>,
}

pub struct CommandSender<C> {
    tx: mpsc::UnboundedSender<RuntimeCommand>,
    state: watch::Receiver<TapeState>,
    expected_mode: TapeMode,
    map: fn(C) -> RuntimeCommand,
}

impl<C> Clone for CommandSender<C> {
    fn clone(&self) -> Self {
        Self {
            tx: self.tx.clone(),
            state: self.state.clone(),
            expected_mode: self.expected_mode,
            map: self.map,
        }
    }
}

impl<C> CommandSender<C> {
    pub(crate) fn new(
        tx: mpsc::UnboundedSender<RuntimeCommand>,
        state: watch::Receiver<TapeState>,
        expected_mode: TapeMode,
        map: fn(C) -> RuntimeCommand,
    ) -> Self {
        Self {
            tx,
            state,
            expected_mode,
            map,
        }
    }

    pub fn dispatch(&self, command: C) -> Result<(), AppError> {
        if self.state.borrow().mode() != self.expected_mode {
            return Err(AppError::new(
                "command is no longer valid for the active app mode",
            ));
        }

        self.tx
            .send((self.map)(command))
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
    use super::RuntimeNode;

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
