#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtistViewModel {
    pub artist_id: tape_core::ArtistId,
    pub artist_name: String,
    pub album_count: usize,
    pub track_count: usize,
}
