use std::collections::HashSet;
use tape_core::TagId;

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
    pub selected_tags: Option<HashSet<TagId>>,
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

impl TrackAvailability {
    pub fn download_status_label(self) -> &'static str {
        match self {
            Self::ReadyLocal => "Downloaded",
            Self::Downloading => "Downloading",
            Self::RemoteOnly | Self::Missing => "Not downloaded",
        }
    }

    pub fn download_button_label(self) -> &'static str {
        match self {
            Self::ReadyLocal => "Downloaded",
            Self::Downloading => "Downloading…",
            Self::RemoteOnly | Self::Missing => "Download",
        }
    }

    pub fn is_downloaded(self) -> bool {
        matches!(self, Self::ReadyLocal)
    }

    pub fn is_downloading(self) -> bool {
        matches!(self, Self::Downloading)
    }

    pub fn can_start_download(self) -> bool {
        matches!(self, Self::RemoteOnly | Self::Missing)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AlbumDownloadStatus {
    Downloaded,
    Downloading,
    Partial,
    NotDownloaded,
    Empty,
}

impl AlbumDownloadStatus {
    pub fn from_track_availabilities(tracks: impl IntoIterator<Item = TrackAvailability>) -> Self {
        let mut total = 0usize;
        let mut downloaded = 0usize;
        let mut downloading = 0usize;

        for availability in tracks {
            total += 1;
            match availability {
                TrackAvailability::ReadyLocal => downloaded += 1,
                TrackAvailability::Downloading => downloading += 1,
                TrackAvailability::RemoteOnly | TrackAvailability::Missing => {}
            }
        }

        if total == 0 {
            Self::Empty
        } else if downloaded == total {
            Self::Downloaded
        } else if downloading > 0 {
            Self::Downloading
        } else if downloaded > 0 {
            Self::Partial
        } else {
            Self::NotDownloaded
        }
    }

    pub fn download_status_label(self) -> &'static str {
        match self {
            Self::Downloaded => "Downloaded",
            Self::Downloading => "Downloading",
            Self::Partial => "Partially downloaded",
            Self::NotDownloaded => "Not downloaded",
            Self::Empty => "No tracks",
        }
    }

    pub fn download_button_label(self) -> &'static str {
        match self {
            Self::Downloaded => "Downloaded",
            Self::Downloading => "Downloading…",
            Self::Partial | Self::NotDownloaded => "Download",
            Self::Empty => "No tracks",
        }
    }

    pub fn is_downloaded(self) -> bool {
        matches!(self, Self::Downloaded)
    }

    pub fn is_downloading(self) -> bool {
        matches!(self, Self::Downloading)
    }

    pub fn can_start_download(self) -> bool {
        matches!(self, Self::Partial | Self::NotDownloaded)
    }
}
