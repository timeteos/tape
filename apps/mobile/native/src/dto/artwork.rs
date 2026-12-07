use serde::{Deserialize, Serialize};
use tape_app::Artwork;

/// `tape_app::Artwork`: a cover's files, to draw it at any size.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtworkDto {
    /// `(edge in pixels, path)`, smallest first.
    pub thumbnails: Vec<(u32, String)>,
    /// The cover itself, when it is on this phone.
    pub original: Option<String>,
}

impl From<&Artwork> for ArtworkDto {
    fn from(artwork: &Artwork) -> Self {
        Self {
            thumbnails: artwork
                .thumbnails
                .iter()
                .map(|(edge_px, path)| (*edge_px, path.display().to_string()))
                .collect(),
            original: artwork
                .original
                .as_ref()
                .map(|path| path.display().to_string()),
        }
    }
}
