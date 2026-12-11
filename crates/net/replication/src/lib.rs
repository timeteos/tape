//! `tape.replication/17`: synchronizes a library's operation log between
//! devices.
//!
//! The crate depends on neither SQLite nor sockets. It talks to peers through
//! [`tape_network::Network`] and to storage through [`OpLog`], so it can be
//! tested with a simulated network and an in-memory log (see `tests/`).
//!
//! # What the protocol guarantees
//!
//! - **Causal delivery:** an operation is appended only after its whole
//!   causal past (its basis: its author's previous operations and latest
//!   `Observed`, see [`tape_core::ops`]). Consequence: every log is
//!   prefix-closed per author, so a clock is an exact description of a log's
//!   contents.
//! - **No loss, no duplicates:** an operation appended anywhere eventually
//!   reaches every device that keeps syncing with a connected set of peers,
//!   and is appended once per device.
//! - **Convergence of the log:** two devices that synced with each other,
//!   with no new operations in between, hold the same set of operations.
//! - **Idempotence:** any step can be lost, repeated or retried (lost
//!   responses, duplicated requests, concurrent syncs) without breaking the
//!   above.
//! - **Wrong clocks are contained:** an operation dated more than a day
//!   ahead of the receiver's clock is held back with what depends on it
//!   ([`Selection::held`]) and reported in the [`SyncReport`]. It is
//!   delivered once the receiver's clock catches up, so delivery is delayed,
//!   never lost.
//!
//! # What it does not guarantee
//!
//! That two devices with the same operations show the same *catalog*: that
//! depends on the projection being independent of the order of concurrent
//! operations, which is the catalog's responsibility (ADR 0001). The protocol
//! only promises the same set of operations, delivered in a causal order.
//!
//! # Exchange
//!
//! `sync_with(peer)`: `Hello` (get the peer's clock), then `Pull` pages of
//! operations this log is missing, then `Push` pages of operations the peer
//! is missing. Pages are in causal order; the receiver appends the causally
//! ready prefix of each page, minus what it holds back, and reports both.

mod causal;
mod messages;
mod oplog;
mod replicator;

pub use causal::{Selection, select_ready};
pub use messages::{LibraryId, PROTOCOL, RemoteError, Request, Response};
pub use oplog::{LogError, MemoryLog, OpLog, Page};
pub use replicator::{
    Activity, MAX_PAGE, Outcome, PeerActivity, Progress, ReplicationError, Replicator,
    ReplicatorConfig, Serving, SyncEvent, SyncReport, WallClock,
};
