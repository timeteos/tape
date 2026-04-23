#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LibraryGroupBy {
    #[default]
    Track,
    Album,
    Artist,
}

impl LibraryGroupBy {
    pub fn label(self) -> &'static str {
        match self {
            Self::Track => "Track",
            Self::Album => "Album",
            Self::Artist => "Artist",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LibraryViewQuery {
    pub search_query: String,
    pub group_by: LibraryGroupBy,
    pub sort_attribute: TrackSortAttribute,
    pub sort_ascending: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TrackSortAttribute {
    Title,
    Album,
    #[default]
    Artist,
    Duration,
}

impl TrackSortAttribute {
    pub fn label(self) -> &'static str {
        match self {
            Self::Title => "Title",
            Self::Album => "Album",
            Self::Artist => "Artist",
            Self::Duration => "Duration",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AlbumSortAttribute {
    Name,
    #[default]
    Artist,
}

impl AlbumSortAttribute {
    pub fn label(self) -> &'static str {
        match self {
            Self::Name => "Name",
            Self::Artist => "Artist",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackAvailability {
    ReadyLocal,
    Downloading,
    RemoteOnly,
    Missing,
}
