pub mod album;
pub mod artist;
mod elo;
pub mod import;
mod loudness;
pub mod lyrics;
pub mod ops;
pub mod query;

pub use album::{Album, AlbumGroup, AlbumSort, AlbumSortOrder};
pub use artist::{Artist, ArtistLink, ArtistSort};
pub use elo::{DuelOutcome, Elo, expected_score};
pub use loudness::Loudness;
pub use query::{
    AlbumGroupQuery, AlbumQuery, ArtistQuery, Placement, SortOrder, TagQuery, TrackFilter,
    TrackQuery, TrackSort, TrackSortOrder,
};

use serde::{Deserialize, Serialize};

/// The ids views and the UI use: opaque strings. Tracks and tags convert
/// from and to the typed ids of [`ops`] (`From` / `TryFrom`).
macro_rules! string_id {
    ($name:ident) => {
        #[derive(
            Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize,
        )]
        #[serde(transparent)]
        pub struct $name(pub String);

        impl From<&str> for $name {
            fn from(value: &str) -> Self {
                Self(value.to_owned())
            }
        }

        impl From<String> for $name {
            fn from(value: String) -> Self {
                Self(value)
            }
        }

        impl From<&$name> for $name {
            fn from(value: &$name) -> Self {
                value.clone()
            }
        }
    };
}

string_id!(TrackId);
string_id!(AlbumId);
string_id!(ArtistId);
string_id!(TagId);
string_id!(LibraryId);

pub use ops::{BlobId, TrackArtist, TrackArtists, join_artist_names};
