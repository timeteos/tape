//! Both sides of the protocol, over any [`Network`] and any [`OpLog`].

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use tape_core::ops::{Clock, Timestamp};
use tape_network::{Network, NetworkError, PeerId};
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;

use crate::causal::select_ready;
use crate::messages::{LibraryId, PROTOCOL, RemoteError, Request, Response};
use crate::oplog::{LogError, OpLog};

/// Upper bound on a page served to a peer, whatever it asks for.
pub const MAX_PAGE: u32 = 1024;

// Even a worst-case full page of maximally sized operations plus message
// framing and clocks must fit comfortably inside the LAN transport limit.
const _: () = assert!(
    MAX_PAGE as usize * tape_core::ops::MAX_OP_BYTES + 64 * 1024 <= tape_network::MAX_MESSAGE_BYTES
);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReplicatorConfig {
    /// Operations per Pull or Push message.
    pub page_size: u32,
}

impl Default for ReplicatorConfig {
    fn default() -> Self {
        Self {
            page_size: MAX_PAGE,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SyncReport {
    /// Operations received from the peer and appended locally.
    pub pulled: usize,
    /// Operations sent to the peer and acknowledged (applied or held back).
    pub pushed: usize,
    /// Operations from the peer that this device held back: dated more than
    /// a day ahead of its clock, or depending on one that is. The latest
    /// held back from each device. Not empty means a clock is wrong (this
    /// device's or the author's): the app tells the user.
    pub held: Clock,
    /// Operations of this device's log that the peer held back.
    pub held_by_peer: Clock,
}

/// What is happening with each peer, for whoever shows it
/// ([`Replicator::activity`]).
pub type Activity = BTreeMap<PeerId, PeerActivity>;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PeerActivity {
    /// A sync with this peer is running.
    pub running: Option<Progress>,
    /// This peer is pulling pages from this device. Cleared by its last
    /// page or its next `Hello`; a peer that stops halfway leaves it, so
    /// read it with [`Serving::at`].
    pub serving: Option<Serving>,
    /// How the last sync with this peer ended.
    pub last: Option<Outcome>,
    /// When this peer last answered a request or sent one for this
    /// library, by this device's clock.
    pub last_heard: Option<Timestamp>,
}

/// A peer pulling pages from this device: operations sent so far and the
/// estimated total, as in [`Progress`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Serving {
    pub sent: u64,
    pub to_send: u64,
    /// When it asked for the last page, by this device's clock.
    pub at: Timestamp,
}

/// A running sync. The totals are estimated from the two clocks: held-back
/// operations can make the counts end short of them, and operations
/// written during the sync raise them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Progress {
    pub received: u64,
    pub to_receive: u64,
    pub sent: u64,
    /// Known once pulling is done.
    pub to_send: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    /// When it ended, by this device's clock.
    pub at: Timestamp,
    pub result: Result<SyncReport, ReplicationError>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SyncEvent {
    Started {
        peer: PeerId,
    },
    Finished {
        peer: PeerId,
        report: SyncReport,
    },
    Failed {
        peer: PeerId,
        error: ReplicationError,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReplicationError {
    Network(NetworkError),
    Log(LogError),
    /// The peer answered with an error.
    Remote(RemoteError),
    /// The peer broke the protocol (bad message, operations out of order).
    Protocol(String),
    /// The sync was dropped before the end (a timeout, the library closed).
    Interrupted,
}

impl fmt::Display for ReplicationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Network(error) => write!(f, "network: {error}"),
            Self::Log(error) => write!(f, "local log: {error}"),
            Self::Remote(error) => write!(f, "peer: {error}"),
            Self::Protocol(message) => write!(f, "protocol violation: {message}"),
            Self::Interrupted => f.write_str("interrupted"),
        }
    }
}

impl std::error::Error for ReplicationError {}

impl From<NetworkError> for ReplicationError {
    fn from(error: NetworkError) -> Self {
        Self::Network(error)
    }
}

impl From<LogError> for ReplicationError {
    fn from(error: LogError) -> Self {
        Self::Log(error)
    }
}

/// This device's clock, in milliseconds since the Unix epoch.
pub type WallClock = Arc<dyn Fn() -> Timestamp + Send + Sync>;

fn system_clock() -> Timestamp {
    let elapsed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    Timestamp(u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX))
}

/// Replicates one library's operation log with peers.
pub struct Replicator<L, N> {
    library: LibraryId,
    log: Arc<L>,
    network: Arc<N>,
    config: ReplicatorConfig,
    wall_clock: WallClock,
    activity: watch::Sender<Activity>,
}

impl<L: OpLog, N: Network> Replicator<L, N> {
    pub fn new(library: LibraryId, log: Arc<L>, network: Arc<N>) -> Self {
        Self {
            library,
            log,
            network,
            config: ReplicatorConfig::default(),
            wall_clock: Arc::new(system_clock),
            activity: watch::Sender::new(Activity::new()),
        }
    }

    pub fn with_config(mut self, config: ReplicatorConfig) -> Self {
        self.config = config;
        self
    }

    /// Replace the system clock, used to hold back operations dated too far
    /// in the future (tests).
    pub fn with_wall_clock(mut self, wall_clock: WallClock) -> Self {
        self.wall_clock = wall_clock;
        self
    }

    pub fn log(&self) -> &Arc<L> {
        &self.log
    }

    /// Each peer's sync: running (with its progress) and how the last one
    /// ended. Changes at every page.
    pub fn activity(&self) -> watch::Receiver<Activity> {
        self.activity.subscribe()
    }

    /// Serve peers' requests until the network drops the listener. The
    /// listener is registered before this returns, so peers can sync with
    /// this node as soon as it is called.
    pub fn start_server(self: &Arc<Self>) -> JoinHandle<()> {
        let mut incoming = self.network.listen(PROTOCOL);
        let this = Arc::clone(self);
        tokio::spawn(async move {
            while let Some(request) = incoming.recv().await {
                let from = request.from().clone();
                let response = match Request::decode(request.payload()) {
                    Ok(decoded) => this.handle(&from, decoded).await,
                    Err(error) => Response::Error(RemoteError::BadRequest(error.to_string())),
                };
                let bytes = response.encode().unwrap_or_else(|error| {
                    Response::Error(RemoteError::Storage(error.to_string()))
                        .encode()
                        .expect("a short error always encodes")
                });
                request.respond(bytes);
            }
        })
    }

    /// Answer one request from a peer.
    pub async fn handle(&self, from: &PeerId, request: Request) -> Response {
        if request.library() != &self.library {
            return Response::Error(RemoteError::WrongLibrary {
                served: self.library.clone(),
            });
        }
        self.heard(from);
        match self.handle_valid(from, request).await {
            Ok(response) => response,
            Err(error) => Response::Error(RemoteError::Storage(error.0)),
        }
    }

    async fn handle_valid(&self, from: &PeerId, request: Request) -> Result<Response, LogError> {
        Ok(match request {
            Request::Hello { .. } => {
                self.activity.send_modify(|activity| {
                    activity.entry(from.clone()).or_default().serving = None;
                });
                Response::Hello {
                    clock: self.log.clock().await?,
                }
            }
            Request::Pull { known, limit, .. } => {
                let page = self
                    .log
                    .missing_from(&known, limit.clamp(1, MAX_PAGE) as usize)
                    .await?;
                // Operations left to send, this page included.
                let left = if page.more {
                    missing(&known, &self.log.clock().await?)
                } else {
                    0
                };
                let page_len = page.operations.len() as u64;
                let at = (self.wall_clock)();
                self.activity.send_modify(|activity| {
                    let peer = activity.entry(from.clone()).or_default();
                    let before = peer.serving.map_or(0, |serving| serving.sent);
                    let sent = before + page_len;
                    peer.serving = page.more.then_some(Serving {
                        sent,
                        to_send: (before + left).max(sent),
                        at,
                    });
                });
                Response::Operations {
                    operations: page.operations,
                    more: page.more,
                }
            }
            Request::Push {
                operations, held, ..
            } => {
                let selection = select_ready(
                    &self.log.clock().await?,
                    held,
                    operations,
                    (self.wall_clock)(),
                );
                self.log.append(selection.ready).await?;
                Response::Pushed {
                    clock: self.log.clock().await?,
                    stopped_at: selection.stopped_at,
                    held: selection.held,
                }
            }
        })
    }

    /// Exchange operations with one peer, in both directions: pull what this
    /// log is missing, then push what the peer is missing.
    ///
    /// Safe to retry after any error, and safe to run concurrently with other
    /// syncs: every step is idempotent.
    pub async fn sync_with(&self, peer: &PeerId) -> Result<SyncReport, ReplicationError> {
        let mut running = Running::start(self, peer);
        let result = self.exchange(peer, &mut running).await;
        running.finish(result.clone());
        result
    }

    async fn exchange(
        &self,
        peer: &PeerId,
        running: &mut Running<'_>,
    ) -> Result<SyncReport, ReplicationError> {
        let mut report = SyncReport::default();
        let library = self.library.clone();
        let limit = self.config.page_size.clamp(1, MAX_PAGE);

        let Response::Hello {
            clock: mut peer_clock,
        } = self
            .call(
                peer,
                Request::Hello {
                    library: library.clone(),
                },
            )
            .await?
        else {
            return Err(unexpected("Hello"));
        };
        let ours = self.log.clock().await?;
        running.update(|progress| progress.to_receive = missing(&ours, &peer_clock));

        let pull = |known| {
            self.call(
                peer,
                Request::Pull {
                    library: library.clone(),
                    known,
                    limit,
                },
            )
        };
        let mut response = pull(ours).await?;
        loop {
            let applied = self.log.clock().await?;
            let Response::Operations { operations, more } = response else {
                return Err(unexpected("Operations"));
            };
            let received = operations.len();
            let selection = select_ready(
                &applied,
                std::mem::take(&mut report.held),
                operations,
                (self.wall_clock)(),
            );
            report.held = selection.held;
            if let Some(id) = selection.stopped_at {
                return Err(ReplicationError::Protocol(format!(
                    "peer sent {id} before its dependencies"
                )));
            }
            report.pulled += selection.ready.len();
            if !more {
                self.log.append(selection.ready).await?;
                running.update(|progress| progress.received = report.pulled as u64);
                break;
            }
            if received == 0 {
                return Err(ReplicationError::Protocol(
                    "peer announced more operations but sent none".to_owned(),
                ));
            }
            // Ask for the next page using the clock this append will
            // produce. A failed pull must still let the append settle.
            let mut known = applied;
            known.merge(&report.held);
            for operation in &selection.ready {
                known.observe(operation.id);
            }
            let (pulled, appended) = tokio::join!(
                biased;
                pull(known),
                self.log.append(selection.ready),
            );
            appended?;
            running.update(|progress| progress.received = report.pulled as u64);
            response = pulled?;
        }

        let ours = self.log.clock().await?;
        running.update(|progress| progress.to_send = missing(&peer_clock, &ours));
        loop {
            let page = self.log.missing_from(&peer_clock, limit as usize).await?;
            if page.operations.is_empty() {
                break;
            }
            let sent = page.operations.len();
            let request = Request::Push {
                library: library.clone(),
                operations: page.operations,
                held: report.held_by_peer.clone(),
            };
            let Response::Pushed {
                clock,
                stopped_at,
                held,
            } = self.call(peer, request).await?
            else {
                return Err(unexpected("Pushed"));
            };
            if let Some(id) = stopped_at {
                return Err(ReplicationError::Protocol(format!("peer refused {id}")));
            }
            let before = peer_clock.clone();
            peer_clock.merge(&clock);
            // What the peer held back counts as delivered for this sync; the
            // next sync offers it again.
            peer_clock.merge(&held);
            report.held_by_peer.merge(&held);
            if peer_clock == before {
                return Err(ReplicationError::Protocol(
                    "peer acknowledged a push without applying it".to_owned(),
                ));
            }
            report.pushed += sent;
            running.update(|progress| progress.sent = report.pushed as u64);
            if !page.more {
                break;
            }
        }

        Ok(report)
    }

    /// Sync with every reachable peer, one after the other, reporting
    /// progress as a stream of events. The stream ends when all are done.
    pub fn sync_all(self: &Arc<Self>) -> mpsc::UnboundedReceiver<SyncEvent> {
        let (events, stream) = mpsc::unbounded_channel();
        let peers: Vec<PeerId> = self.network.peers().borrow().iter().cloned().collect();
        let this = Arc::clone(self);
        tokio::spawn(async move {
            for peer in peers {
                // Nobody listening to the events is not a reason to stop syncing.
                let _ = events.send(SyncEvent::Started { peer: peer.clone() });
                let event = match this.sync_with(&peer).await {
                    Ok(report) => SyncEvent::Finished { peer, report },
                    Err(error) => SyncEvent::Failed { peer, error },
                };
                let _ = events.send(event);
            }
        });
        stream
    }

    async fn call(&self, peer: &PeerId, request: Request) -> Result<Response, ReplicationError> {
        let payload = request
            .encode()
            .map_err(|error| ReplicationError::Log(LogError(error.to_string())))?;
        let bytes = self.network.request(peer, PROTOCOL, payload).await?;
        self.heard(peer);
        match Response::decode(&bytes)
            .map_err(|error| ReplicationError::Protocol(error.to_string()))?
        {
            Response::Error(error) => Err(ReplicationError::Remote(error)),
            response => Ok(response),
        }
    }

    fn heard(&self, peer: &PeerId) {
        let now = (self.wall_clock)();
        self.activity.send_modify(|activity| {
            activity.entry(peer.clone()).or_default().last_heard = Some(now);
        });
    }
}

/// Operations in `theirs` that `ours` lacks.
fn missing(ours: &Clock, theirs: &Clock) -> u64 {
    theirs
        .iter()
        .map(|(device, sequence)| u64::from(sequence.saturating_sub(ours.get(device))))
        .sum()
}

/// A sync in [`Replicator::activity`]: running from its start, then its
/// outcome; [`ReplicationError::Interrupted`] if it is dropped before the
/// end.
struct Running<'a> {
    activity: &'a watch::Sender<Activity>,
    wall_clock: &'a WallClock,
    peer: PeerId,
    finished: bool,
}

impl<'a> Running<'a> {
    fn start<L, N>(replicator: &'a Replicator<L, N>, peer: &PeerId) -> Self {
        replicator.activity.send_modify(|activity| {
            activity.entry(peer.clone()).or_default().running = Some(Progress::default());
        });
        Self {
            activity: &replicator.activity,
            wall_clock: &replicator.wall_clock,
            peer: peer.clone(),
            finished: false,
        }
    }

    fn update(&mut self, change: impl FnOnce(&mut Progress)) {
        self.activity.send_modify(|activity| {
            if let Some(progress) = activity
                .get_mut(&self.peer)
                .and_then(|peer| peer.running.as_mut())
            {
                change(progress);
                progress.to_receive = progress.to_receive.max(progress.received);
                progress.to_send = progress.to_send.max(progress.sent);
            }
        });
    }

    fn finish(&mut self, result: Result<SyncReport, ReplicationError>) {
        self.finished = true;
        let outcome = Outcome {
            at: (self.wall_clock)(),
            result,
        };
        self.activity.send_modify(|activity| {
            let peer = activity.entry(self.peer.clone()).or_default();
            peer.running = None;
            peer.last = Some(outcome);
        });
    }
}

impl Drop for Running<'_> {
    fn drop(&mut self) {
        if !self.finished {
            self.finish(Err(ReplicationError::Interrupted));
        }
    }
}

fn unexpected(expected: &str) -> ReplicationError {
    ReplicationError::Protocol(format!("expected a {expected} response"))
}
