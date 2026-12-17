//! Controllers never replace the local playback nodes (native controls and
//! incoming requests always address those). The mobile UI observes both.
mod client;
mod server;

use crate::runtime::RuntimeNode;
use crate::state::app::AppState;
use crate::{
    AppError, AppResult, Order, PlaybackCommand, PlaybackState, PlayerVersion, PlayerViewModel,
    Repeat, TracklistViewModel,
};
pub(crate) use client::{quick, select, send, set_volume};

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{
    Mutex,
    atomic::{AtomicU64, Ordering},
};
use tape_core::{TagId, TrackId, TrackQuery};
use tape_network::{Network, PeerId};
use tape_remote::Request;
use tokio::sync::{mpsc, watch};

/// A physical output currently used by a player. Its opaque id is checked
/// again at the time of a write. Levels are percentages of normal volume.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutputVolume {
    pub id: String,
    pub name: String,
    pub percent: u8,
    pub muted: bool,
}

/// Desktop only. These calls may block and run on the blocking pool.
pub trait VolumeControl: Send + Sync {
    fn outputs(&self) -> Vec<OutputVolume>;
    fn set(&self, id: &str, percent: u8) -> Result<(), String>;
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RemoteView {
    pub status: RemoteStatus,
    pub player: Option<PlayerViewModel>,
    pub tracklist: TracklistViewModel,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteStatus {
    pub device: Option<String>,
    pub connected: bool,
    /// Reported tracks in the remote tracklist page.
    pub available: Vec<String>,
    pub summaries: HashMap<String, Summary>,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Summary {
    pub session: String,
    pub outputs: Vec<OutputVolume>,
    pub title: String,
    pub artist: String,
    pub playing: bool,
}

#[derive(Serialize, Deserialize, Debug)]
enum Action {
    Volume {
        output: String,
        percent: u8,
    },
    Listing {
        query: TrackQuery,
        order: Order,
        tag: Option<TagId>,
    },
    Playback(PlaybackCommand),
}
#[derive(Serialize, Deserialize)]
enum Reply {
    Summary(Summary),
    State {
        session: u64,
        revision: u64,
        list: u64,
        player: Option<Now>,
        prompt: Option<u64>,
    },
    Page {
        token: crate::TracklistVersion,
        total: usize,
        start: usize,
        head: Option<usize>,
        queued: usize,
        repeat: Repeat,
        entries: Vec<(u64, TrackId)>,
    },
    Changed,
    Refused(String),
    Done(Option<u64>),
}
#[derive(Serialize, Deserialize)]
struct Now {
    version: PlayerVersion,
    track: TrackId,
    title: String,
    artist: String,
    album: Option<String>,
    state: PlaybackState,
    position: u64,
    moving: bool,
    duration: Option<u64>,
}

pub(crate) struct Remote {
    pub view: RuntimeNode<RemoteView>,
    pub commands: tokio::sync::Mutex<()>,
    pub picker: watch::Sender<bool>,
    refresh_picker: tokio::sync::Notify,
    // Picker actions and the selected player share a request sequence.
    outbound: Mutex<HashMap<PeerId, std::sync::Arc<tokio::sync::Mutex<()>>>>,
    pub foreground: watch::Sender<bool>,
    selection: Mutex<Option<client::Selection>>,
    session: u64,
    seq: AtomicU64,
    revision: watch::Sender<u64>,
    server: Mutex<server::History>,
}
impl Default for Remote {
    fn default() -> Self {
        Self {
            view: RuntimeNode::named("app.remote", RemoteView::default()),
            commands: Default::default(),
            picker: watch::channel(false).0,
            refresh_picker: Default::default(),
            outbound: Default::default(),
            foreground: watch::channel(true).0,
            selection: Default::default(),
            session: rand::random(),
            seq: AtomicU64::new(1),
            revision: watch::channel(1).0,
            server: Default::default(),
        }
    }
}
impl Remote {
    pub(crate) fn selected(&self) -> bool {
        self.selection.lock().unwrap().is_some()
    }
}
pub(crate) fn start(state: &AppState, runtime: &tokio::runtime::Handle) {
    let Some(network) = &state.device.network else {
        return;
    };
    let inbox = network.lan.listen(tape_remote::PROTOCOL);
    let s = state.clone();
    state.spawn_session_task(
        runtime,
        tape_remote::serve(
            inbox,
            state.library.info.library_id.0.clone(),
            move |peer, request| server::respond(s.clone(), peer, request),
        ),
    );
    let s = state.clone();
    let mut player = s.player.view_node().updates;
    let mut list = s.playback.state();
    state.spawn_session_task(runtime, async move {
        loop {
            tokio::select! {
                r = player.changed() => if r.is_err() { break },
                r = list.changed() => if r.is_err() { break },
            }
            s.remote.revision.send_modify(|n| *n += 1);
        }
    });
    state.spawn_session_task(runtime, client::picker(state.clone()));
}
