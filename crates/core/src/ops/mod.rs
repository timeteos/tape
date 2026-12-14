//! The operations a library is made of, as specified in ADR 0001.
//!
//! - [`Operation`]: an id, a timestamp and a kind. No basis: the basis of an
//!   operation is implied by its author's latest [`OperationKind::Observed`].
//! - [`Author`]: the writing side. Numbers a device's operations, sets their
//!   hybrid timestamps and inserts `Observed` operations when needed.
//! - [`readiness`] and [`Bases`]: the receiving side. When an operation can be
//!   applied, and what its author had seen when writing it.
//! - [`wire`]: the binary encoding, fixed-size except for text.
//!
//! The ids here (`DeviceId`, `TrackId`, ...) are typed. The string ids at the
//! crate root are what views and the UI use as opaque keys; `From` /
//! `TryFrom` convert between the two (a track is `"<device hex>-<sequence>"`).

mod artists;
mod author;
mod causal;
mod clock;
mod ids;
mod operation;
pub mod position;
pub use position::{MAX_POSITION_BYTES, Position, PositionError};
pub mod wire;

pub use artists::{
    InvalidTrackArtists, MAX_TRACK_ARTISTS, TrackArtist, TrackArtists, UNKNOWN_ARTIST,
    join_artist_names,
};
pub use author::{Author, MAX_CLOCK_LEAD_MS, WriteError, is_from_the_future};
pub use causal::{Bases, Ordered, Readiness, causal_order, readiness};
pub use clock::{Clock, Timestamp, Version};
pub use ids::{BlobId, DeviceId, DeviceKey, DiscoverySecret, OpId, ParseIdError, TagId, TrackId};
pub use operation::{
    ArtistValue, Cover, DevicePlatform, InvalidOperation, MAX_BROWSING_ID_BYTES, MAX_DEVICES,
    MAX_FILES_PER_OPERATION, MAX_OP_BYTES, MAX_TAG_ADDS_PER_OPERATION, MAX_TAG_NAME_CHARS,
    MAX_TEXT_BYTES, MAX_TRACKS_PER_OPERATION, NewTrack, Operation, OperationKind, PlaySource,
    TagValue, TrackField, TrackValue,
};
