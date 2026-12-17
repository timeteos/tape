//! Transport abstraction shared by every protocol crate (replication,
//! discovery, transfer).
//!
//! A [`Network`] only moves opaque payloads between peers, tagged with a
//! [`Protocol`] identifier so several protocols can share one connection.
//! Protocol crates own their message types and their encoding; nothing in
//! this crate knows what a payload means.
//!
//! The [`sim`] module provides an in-memory network with partitions and lost
//! or duplicated messages, used to test protocols deterministically.

#[cfg(feature = "lan")]
mod auth;
#[cfg(feature = "lan")]
mod deadline;
#[cfg(feature = "lan")]
pub mod discovery;
#[cfg(feature = "lan")]
pub mod files;
#[cfg(feature = "lan")]
pub mod identity;
#[cfg(feature = "lan")]
pub mod lan;
#[cfg(feature = "lan")]
pub mod pairing;
pub mod pairing_code;
pub mod sim;
#[cfg(feature = "lan")]
mod tls;

use std::collections::BTreeSet;
use std::fmt;
use std::future::Future;
use std::time::Duration;

use tokio::sync::{mpsc, oneshot, watch};

/// Largest request or response payload the network transport carries.
pub const MAX_MESSAGE_BYTES: usize = 32 << 20;

/// Every request tells the peer the port its sender listens on.
#[cfg(feature = "lan")]
pub(crate) const PORT_HEADER_NAME: &str = "x-tape-port";

/// Identifies a device on the network.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PeerId(pub String);

impl fmt::Display for PeerId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<&str> for PeerId {
    fn from(value: &str) -> Self {
        Self(value.to_owned())
    }
}

impl From<String> for PeerId {
    fn from(value: String) -> Self {
        Self(value)
    }
}

/// Names a protocol and its version, e.g. `tape.replication/0`.
///
/// A peer that does not serve a protocol (or serves another version of it)
/// answers [`NetworkError::NoHandler`] instead of misreading the payload.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Protocol(pub &'static str);

impl fmt::Display for Protocol {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NetworkError {
    /// The peer is unknown, partitioned away, or the request was lost.
    Unreachable(PeerId),
    /// The request may have been delivered, but no response arrived. The
    /// caller cannot know whether the peer acted on it.
    Timeout(PeerId),
    /// The peer does not serve this protocol.
    NoHandler { peer: PeerId, protocol: Protocol },
}

impl fmt::Display for NetworkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreachable(peer) => write!(f, "peer {peer} is unreachable"),
            Self::Timeout(peer) => write!(f, "no response from peer {peer}"),
            Self::NoHandler { peer, protocol } => {
                write!(f, "peer {peer} does not serve {protocol}")
            }
        }
    }
}

impl std::error::Error for NetworkError {}

/// A request received from a peer, waiting for its response.
///
/// Dropping it without calling [`Incoming::respond`] makes the caller see a
/// [`NetworkError::Timeout`].
#[derive(Debug)]
pub struct Incoming {
    from: PeerId,
    payload: Vec<u8>,
    reply: oneshot::Sender<Vec<u8>>,
}

impl Incoming {
    pub fn new(from: PeerId, payload: Vec<u8>, reply: oneshot::Sender<Vec<u8>>) -> Self {
        Self {
            from,
            payload,
            reply,
        }
    }

    pub fn from(&self) -> &PeerId {
        &self.from
    }

    pub fn payload(&self) -> &[u8] {
        &self.payload
    }

    /// Resolves when the caller stops waiting for this response.
    pub async fn cancelled(&mut self) {
        self.reply.closed().await;
    }

    pub fn respond(self, payload: Vec<u8>) {
        // The caller may have given up already; that is its problem, not ours.
        let _ = self.reply.send(payload);
    }
}

/// What a protocol crate needs from the network.
///
/// Implementations: the simulated network in [`sim`], and the real LAN
/// transport in `lan`. Authentication of peers belongs to the implementation:
/// requests from untrusted devices never reach a listener.
pub trait Network: Send + Sync + 'static {
    /// This device's id.
    fn local_peer(&self) -> &PeerId;

    /// The peers currently reachable, kept up to date.
    fn peers(&self) -> watch::Receiver<BTreeSet<PeerId>>;

    /// Send one request and wait for its response.
    fn request(
        &self,
        peer: &PeerId,
        protocol: Protocol,
        payload: Vec<u8>,
    ) -> impl Future<Output = Result<Vec<u8>, NetworkError>> + Send;

    /// Check that a peer is reachable and measure the round trip.
    fn ping(&self, peer: &PeerId) -> impl Future<Output = Result<Duration, NetworkError>> + Send;

    /// Start receiving requests for `protocol`. Registering a protocol again
    /// replaces the previous listener.
    fn listen(&self, protocol: Protocol) -> mpsc::Receiver<Incoming>;
}
