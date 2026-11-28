use crate::{CollectionFiles, DeviceSyncViewModel, SyncProblem};

impl DeviceSyncViewModel {
    /// A successful sync reached the peer in this session even if a clock held back operations.
    /// A running sync may still be connecting.
    pub fn can_provide_files(&self) -> bool {
        self.reachable
            && self.last_synced_at_ms.is_some()
            && matches!(self.problem, None | Some(SyncProblem::ClockAhead))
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
