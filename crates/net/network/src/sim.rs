//! In-memory network for deterministic protocol tests.
//!
//! A [`SimNetwork`] is a little world of nodes. Each [`SimNode`] implements
//! [`Network`]. Tests can cut and heal links between nodes and make the
//! network lose requests, lose responses, or deliver requests twice, with
//! probabilities driven by a seeded [`SimRng`], so a failing run can be
//! replayed from its seed (on a current-thread runtime).

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use tokio::sync::{mpsc, oneshot, watch};

use crate::{Incoming, Network, NetworkError, PeerId, Protocol};

const LISTENER_QUEUE: usize = 64;

/// Fault probabilities, each between 0.0 and 1.0.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct SimConfig {
    /// The request never reaches the peer; the caller sees `Unreachable`.
    pub request_loss: f64,
    /// The peer handles the request but the response is lost; the caller sees
    /// `Timeout` although the peer acted on it.
    pub response_loss: f64,
    /// The request is delivered twice; the second response is discarded.
    pub duplication: f64,
}

impl SimConfig {
    pub const RELIABLE: Self = Self {
        request_loss: 0.0,
        response_loss: 0.0,
        duplication: 0.0,
    };
}

/// Small deterministic random generator (SplitMix64). Not for cryptography.
#[derive(Debug, Clone)]
pub struct SimRng(u64);

impl SimRng {
    pub fn new(seed: u64) -> Self {
        Self(seed)
    }

    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform in `0..bound`. `bound` must be non-zero.
    pub fn below(&mut self, bound: usize) -> usize {
        (self.next_u64() % bound as u64) as usize
    }

    /// True with probability `p`.
    pub fn chance(&mut self, p: f64) -> bool {
        p > 0.0 && ((self.next_u64() >> 11) as f64 / (1u64 << 53) as f64) < p
    }
}

#[derive(Clone)]
pub struct SimNetwork {
    state: Arc<Mutex<SimState>>,
}

struct SimState {
    config: SimConfig,
    rng: SimRng,
    nodes: BTreeMap<PeerId, NodeEntry>,
    /// Cut links, stored with the smaller id first.
    cuts: BTreeSet<(PeerId, PeerId)>,
}

struct NodeEntry {
    listeners: HashMap<Protocol, mpsc::Sender<Incoming>>,
    peers: watch::Sender<BTreeSet<PeerId>>,
}

impl SimNetwork {
    pub fn new(seed: u64, config: SimConfig) -> Self {
        Self {
            state: Arc::new(Mutex::new(SimState {
                config,
                rng: SimRng::new(seed),
                nodes: BTreeMap::new(),
                cuts: BTreeSet::new(),
            })),
        }
    }

    /// Add a node to the network and return its handle.
    pub fn add_node(&self, id: impl Into<PeerId>) -> SimNode {
        let id = id.into();
        let mut state = lock(&self.state);
        let (peers, _) = watch::channel(BTreeSet::new());
        state.nodes.insert(
            id.clone(),
            NodeEntry {
                listeners: HashMap::new(),
                peers,
            },
        );
        state.refresh_peers();
        SimNode {
            id,
            state: self.state.clone(),
        }
    }

    pub fn set_config(&self, config: SimConfig) {
        lock(&self.state).config = config;
    }

    /// Cut the link between two nodes, in both directions.
    pub fn partition(&self, a: &PeerId, b: &PeerId) {
        let mut state = lock(&self.state);
        state.cuts.insert(link(a, b));
        state.refresh_peers();
    }

    pub fn heal(&self, a: &PeerId, b: &PeerId) {
        let mut state = lock(&self.state);
        state.cuts.remove(&link(a, b));
        state.refresh_peers();
    }

    pub fn heal_all(&self) {
        let mut state = lock(&self.state);
        state.cuts.clear();
        state.refresh_peers();
    }
}

impl SimState {
    fn connected(&self, a: &PeerId, b: &PeerId) -> bool {
        a != b
            && self.nodes.contains_key(a)
            && self.nodes.contains_key(b)
            && !self.cuts.contains(&link(a, b))
    }

    fn refresh_peers(&self) {
        for (id, entry) in &self.nodes {
            let reachable: BTreeSet<PeerId> = self
                .nodes
                .keys()
                .filter(|other| self.connected(id, other))
                .cloned()
                .collect();
            entry.peers.send_if_modified(|current| {
                if *current == reachable {
                    false
                } else {
                    *current = reachable;
                    true
                }
            });
        }
    }
}

/// One node of a [`SimNetwork`].
#[derive(Clone)]
pub struct SimNode {
    id: PeerId,
    state: Arc<Mutex<SimState>>,
}

struct Delivery {
    target: mpsc::Sender<Incoming>,
    lose_request: bool,
    lose_response: bool,
    duplicate: bool,
}

impl SimNode {
    fn plan_delivery(&self, peer: &PeerId, protocol: Protocol) -> Result<Delivery, NetworkError> {
        let mut state = lock(&self.state);
        if !state.connected(&self.id, peer) {
            return Err(NetworkError::Unreachable(peer.clone()));
        }
        let target = state
            .nodes
            .get(peer)
            .and_then(|entry| entry.listeners.get(&protocol))
            .cloned()
            .ok_or_else(|| NetworkError::NoHandler {
                peer: peer.clone(),
                protocol,
            })?;
        let config = state.config;
        Ok(Delivery {
            target,
            lose_request: state.rng.chance(config.request_loss),
            lose_response: state.rng.chance(config.response_loss),
            duplicate: state.rng.chance(config.duplication),
        })
    }
}

impl Network for SimNode {
    fn local_peer(&self) -> &PeerId {
        &self.id
    }

    fn peers(&self) -> watch::Receiver<BTreeSet<PeerId>> {
        lock(&self.state)
            .nodes
            .get(&self.id)
            .expect("sim node is registered")
            .peers
            .subscribe()
    }

    async fn request(
        &self,
        peer: &PeerId,
        protocol: Protocol,
        payload: Vec<u8>,
    ) -> Result<Vec<u8>, NetworkError> {
        let delivery = self.plan_delivery(peer, protocol)?;
        if delivery.lose_request {
            return Err(NetworkError::Unreachable(peer.clone()));
        }

        let closed = || NetworkError::NoHandler {
            peer: peer.clone(),
            protocol,
        };
        let (reply, response) = oneshot::channel();
        delivery
            .target
            .send(Incoming::new(self.id.clone(), payload.clone(), reply))
            .await
            .map_err(|_| closed())?;
        if delivery.duplicate {
            let (reply, _discarded) = oneshot::channel();
            let _ = delivery
                .target
                .send(Incoming::new(self.id.clone(), payload, reply))
                .await;
        }

        let response = response
            .await
            .map_err(|_| NetworkError::Timeout(peer.clone()))?;
        if delivery.lose_response {
            return Err(NetworkError::Timeout(peer.clone()));
        }
        Ok(response)
    }

    async fn ping(&self, peer: &PeerId) -> Result<Duration, NetworkError> {
        if lock(&self.state).connected(&self.id, peer) {
            Ok(Duration::ZERO)
        } else {
            Err(NetworkError::Unreachable(peer.clone()))
        }
    }

    fn listen(&self, protocol: Protocol) -> mpsc::Receiver<Incoming> {
        let (tx, rx) = mpsc::channel(LISTENER_QUEUE);
        lock(&self.state)
            .nodes
            .get_mut(&self.id)
            .expect("sim node is registered")
            .listeners
            .insert(protocol, tx);
        rx
    }
}

fn link(a: &PeerId, b: &PeerId) -> (PeerId, PeerId) {
    if a <= b {
        (a.clone(), b.clone())
    } else {
        (b.clone(), a.clone())
    }
}

fn lock(state: &Mutex<SimState>) -> MutexGuard<'_, SimState> {
    state
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    const ECHO: Protocol = Protocol("test.echo/1");

    fn serve_echo(node: &SimNode) {
        let mut incoming = node.listen(ECHO);
        tokio::spawn(async move {
            while let Some(request) = incoming.recv().await {
                let payload = request.payload().to_vec();
                request.respond(payload);
            }
        });
    }

    #[tokio::test]
    async fn requests_reach_the_listener_and_come_back() {
        let net = SimNetwork::new(1, SimConfig::RELIABLE);
        let a = net.add_node("a");
        let b = net.add_node("b");
        serve_echo(&b);

        let response = a.request(&"b".into(), ECHO, b"hi".to_vec()).await;
        assert_eq!(response.unwrap(), b"hi");
        assert_eq!(*a.peers().borrow(), BTreeSet::from(["b".into()]));
    }

    #[tokio::test]
    async fn partitions_cut_both_directions_and_update_peer_lists() {
        let net = SimNetwork::new(1, SimConfig::RELIABLE);
        let a = net.add_node("a");
        let b = net.add_node("b");
        serve_echo(&a);
        serve_echo(&b);

        net.partition(&"a".into(), &"b".into());
        assert!(matches!(
            a.request(&"b".into(), ECHO, vec![]).await,
            Err(NetworkError::Unreachable(_))
        ));
        assert!(b.ping(&"a".into()).await.is_err());
        assert!(a.peers().borrow().is_empty());

        net.heal_all();
        assert!(a.request(&"b".into(), ECHO, vec![]).await.is_ok());
    }

    #[tokio::test]
    async fn a_peer_without_the_protocol_reports_no_handler() {
        let net = SimNetwork::new(1, SimConfig::RELIABLE);
        let a = net.add_node("a");
        let _b = net.add_node("b");
        assert!(matches!(
            a.request(&"b".into(), ECHO, vec![]).await,
            Err(NetworkError::NoHandler { .. })
        ));
    }

    #[tokio::test]
    async fn a_lost_response_still_reaches_the_peer() {
        let net = SimNetwork::new(
            1,
            SimConfig {
                response_loss: 1.0,
                ..SimConfig::RELIABLE
            },
        );
        let a = net.add_node("a");
        let b = net.add_node("b");
        let mut incoming = b.listen(ECHO);
        let served = tokio::spawn(async move {
            let request = incoming.recv().await.unwrap();
            request.respond(vec![]);
        });

        assert!(matches!(
            a.request(&"b".into(), ECHO, vec![]).await,
            Err(NetworkError::Timeout(_))
        ));
        served.await.unwrap();
    }

    #[test]
    fn the_rng_is_deterministic_and_respects_probabilities() {
        let mut first = SimRng::new(7);
        let mut second = SimRng::new(7);
        let a: Vec<u64> = (0..5).map(|_| first.next_u64()).collect();
        let b: Vec<u64> = (0..5).map(|_| second.next_u64()).collect();
        assert_eq!(a, b);

        let mut rng = SimRng::new(3);
        assert!(!(0..1000).any(|_| rng.chance(0.0)));
        assert!((0..1000).all(|_| rng.chance(1.0)));
        let hits = (0..10_000).filter(|_| rng.chance(0.25)).count();
        assert!((2_000..3_000).contains(&hits), "{hits}");
    }
}
