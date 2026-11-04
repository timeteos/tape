//! The merge rules of `docs/operations.md`, written as plain maps and sets.
//!
//! This is the reference the SQL projection is tested against (ADR 0001,
//! consequence 3): for any history of operations, both must show the same
//! library. It is only ever a `[dev-dependency]`, so it is never compiled
//! into the app.
//!
//! - [`Library`]: applies operations and produces a [`Snapshot`], the
//!   replicated content of a library as views would show it.
//! - [`Replica`]: a device in tests: a library, the [`Author`] that writes its
//!   operations, and its log.
//! - [`random`]: random histories between several replicas.

mod library;
pub mod random;
mod replica;
mod snapshot;

pub use library::{Applied, ApplyError, Library};
pub use replica::{Replica, ReplicaError};
pub use snapshot::{AlbumView, DeviceView, Snapshot, TagView, TrackView};

pub use tape_core::ops::Author;
