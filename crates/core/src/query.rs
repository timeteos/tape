use serde::{Deserialize, Serialize};

use crate::{AlbumId, AlbumSortOrder, ArtistId, ArtistSort, BlobId, TagId, TrackId};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum TrackFilter {
    All,
    /// These tracks (`id IN (...)`).
    Ids(Vec<TrackId>),
    /// Tracks whose audio file is one of these (`blob_id IN (...)`).
    Files(Vec<BlobId>),
    HasTag(TagId),
    HasAnyTag(Vec<TagId>),
    HasAllTags(Vec<TagId>),
    HasNoTags,
    /// Tracks of these albums (`album_id IN (...)`).
    Albums(Vec<AlbumId>),
    /// Tracks naming one of these artists in any of their slots (ADR 0017).
    Artists(Vec<ArtistId>),
    /// Tracks whose album artist is one of these (`album_artist_id IN (...)`).
    AlbumArtists(Vec<ArtistId>),
    /// Tracks whose album credit (`COALESCE(album_artist_id, artist_id_1)`)
    /// is one of these artists.
    AlbumCredits(Vec<ArtistId>),
    /// Tracks whose audio file is on this device (`tracks.on_device`).
    Local,
    And(Vec<TrackFilter>),
    Or(Vec<TrackFilter>),
}

impl TrackFilter {
    pub fn all() -> Self {
        Self::All
    }

    pub fn id(id: impl Into<TrackId>) -> Self {
        Self::Ids(vec![id.into()])
    }

    pub fn has_tag(id: impl Into<TagId>) -> Self {
        Self::HasTag(id.into())
    }

    pub fn has_any_tag(ids: Vec<TagId>) -> Self {
        Self::HasAnyTag(ids)
    }

    pub fn has_all_tags(ids: Vec<TagId>) -> Self {
        Self::HasAllTags(ids)
    }

    pub fn has_no_tags() -> Self {
        Self::HasNoTags
    }

    pub fn album(id: impl Into<AlbumId>) -> Self {
        Self::Albums(vec![id.into()])
    }

    pub fn artist(id: impl Into<ArtistId>) -> Self {
        Self::Artists(vec![id.into()])
    }

    pub fn album_credit(id: impl Into<ArtistId>) -> Self {
        Self::AlbumCredits(vec![id.into()])
    }

    pub fn local() -> Self {
        Self::Local
    }

    pub fn and(filters: Vec<TrackFilter>) -> Self {
        Self::And(filters)
    }

    pub fn or(filters: Vec<TrackFilter>) -> Self {
        Self::Or(filters)
    }
}

/// A gap in a tag's order: just before or just after a track of the tag.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Placement {
    Before(TrackId),
    After(TrackId),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TrackSort {
    TagOrder,
    Title,
    Album,
    /// The track's own year, not its album's.
    Year,
    /// The year of the album this track belongs to.
    AlbumYear,
    Artist,
    Duration,
    TrackNumber,
    Listens,
    Elo,
    /// The size of the audio file.
    Size,
}

impl TrackSort {
    /// The year shown in the track listing follows its highest-ranked year key.
    pub fn year_column(sort: &[TrackSortOrder]) -> Self {
        sort.iter()
            .map(|order| order.sort)
            .find(|key| matches!(key, Self::Year | Self::AlbumYear))
            .unwrap_or(Self::Year)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SortOrder<K> {
    pub sort: K,
    pub ascending: bool,
}

impl<K> SortOrder<K> {
    pub fn new(sort: K, ascending: bool) -> Self {
        Self { sort, ascending }
    }
}

pub type TrackSortOrder = SortOrder<TrackSort>;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrackQuery {
    pub filter: TrackFilter,
    pub sort: Vec<TrackSortOrder>,
    pub sort_ascending: bool,
    pub limit: Option<u32>,
    pub offset: Option<u32>,
}

impl Default for TrackQuery {
    fn default() -> Self {
        Self::new()
    }
}

impl TrackQuery {
    pub fn new() -> Self {
        Self {
            filter: TrackFilter::All,
            sort: Vec::new(),
            sort_ascending: true,
            limit: None,
            offset: None,
        }
    }

    pub fn filter(mut self, filter: TrackFilter) -> Self {
        self.filter = filter;
        self
    }

    pub fn sort(mut self, sort: impl IntoIterator<Item = TrackSort>) -> Self {
        self.sort = sort
            .into_iter()
            .map(|sort| TrackSortOrder::new(sort, self.sort_ascending))
            .collect();
        self
    }

    pub fn sort_orders(mut self, sort: impl IntoIterator<Item = TrackSortOrder>) -> Self {
        self.sort = sort.into_iter().collect();
        self
    }

    pub fn sort_ascending(mut self, ascending: bool) -> Self {
        self.sort_ascending = ascending;
        for sort in &mut self.sort {
            sort.ascending = ascending;
        }
        self
    }

    pub fn limit(mut self, limit: u32) -> Self {
        self.limit = Some(limit);
        self
    }

    pub fn offset(mut self, offset: u32) -> Self {
        self.offset = Some(offset);
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AlbumQuery {
    pub limit: Option<u32>,
    pub offset: Option<u32>,
}

impl Default for AlbumQuery {
    fn default() -> Self {
        Self::new()
    }
}

impl AlbumQuery {
    pub fn new() -> Self {
        Self {
            limit: None,
            offset: None,
        }
    }

    pub fn limit(mut self, limit: u32) -> Self {
        self.limit = Some(limit);
        self
    }

    pub fn offset(mut self, offset: u32) -> Self {
        self.offset = Some(offset);
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AlbumGroupQuery {
    pub track_filter: TrackFilter,
    pub sort: Vec<AlbumSortOrder>,
    pub limit: Option<u32>,
    pub offset: Option<u32>,
}

impl Default for AlbumGroupQuery {
    fn default() -> Self {
        Self::new()
    }
}

impl AlbumGroupQuery {
    pub fn new() -> Self {
        Self {
            track_filter: TrackFilter::All,
            sort: Vec::new(),
            limit: None,
            offset: None,
        }
    }

    pub fn tracks_matching(mut self, filter: TrackFilter) -> Self {
        self.track_filter = filter;
        self
    }

    pub fn sort(mut self, sort: impl IntoIterator<Item = AlbumSortOrder>) -> Self {
        self.sort = sort.into_iter().collect();
        self
    }

    pub fn limit(mut self, limit: u32) -> Self {
        self.limit = Some(limit);
        self
    }

    pub fn offset(mut self, offset: u32) -> Self {
        self.offset = Some(offset);
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtistQuery {
    pub sort: Vec<ArtistSort>,
    /// Only artists named, as track or album artist, on a track matching
    /// this filter.
    pub filter: TrackFilter,
    pub limit: Option<u32>,
    pub offset: Option<u32>,
}

impl Default for ArtistQuery {
    fn default() -> Self {
        Self::new()
    }
}

impl ArtistQuery {
    pub fn new() -> Self {
        Self {
            sort: Vec::new(),
            filter: TrackFilter::All,
            limit: None,
            offset: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TagQuery {
    pub limit: Option<u32>,
    pub offset: Option<u32>,
}

impl Default for TagQuery {
    fn default() -> Self {
        Self::new()
    }
}

impl TagQuery {
    pub fn new() -> Self {
        Self {
            limit: None,
            offset: None,
        }
    }
}
