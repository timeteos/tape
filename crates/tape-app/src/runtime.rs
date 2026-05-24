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

    pub(crate) fn publish(&self, next: V) {
        eprintln!("[tape-app] runtime node published name={}", self.name);
        self.tx.send_replace(next);
    }

    pub(crate) fn refresh(&self) {
        self.publish(self.current());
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
