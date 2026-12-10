use crate::{CollectionFiles, DeviceSyncViewModel, Reachability};

impl DeviceSyncViewModel {
    /// Files are asked only of devices shown as reachable.
    pub fn can_provide_files(&self) -> bool {
        self.reachability == Reachability::Reachable
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CollectionState {
    Empty,
    Partial {
        missing_tracks: u32,
        missing_bytes: u64,
    },
    /// Download was requested for tracks in this collection and is starting.
    Pending,
    Downloading,
    AllHere,
}

/// Availability policy for the catalog's collection counts.
pub trait CollectionAvailability {
    fn download_state(&self) -> CollectionState;
    fn all_here(&self) -> bool;
}

impl CollectionAvailability for CollectionFiles {
    fn download_state(&self) -> CollectionState {
        if self.tracks == 0 {
            CollectionState::Empty
        } else if self.downloading > 0 {
            CollectionState::Downloading
        } else if self.pending > 0 {
            CollectionState::Pending
        } else if self.all_here() {
            CollectionState::AllHere
        } else {
            CollectionState::Partial {
                missing_tracks: self.tracks - self.local,
                missing_bytes: self.bytes.saturating_sub(self.local_bytes),
            }
        }
    }

    fn all_here(&self) -> bool {
        self.tracks > 0 && self.local >= self.tracks
    }
}

#[cfg(test)]
mod tests;
