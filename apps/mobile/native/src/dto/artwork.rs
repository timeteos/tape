use serde::{Deserialize, Serialize};
use tape_app::{Artwork, ImageSize};

/// `tape_app::Artwork`: a cover's files, to draw it at any size.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtworkDto {
    /// `(edge in pixels, path)`, smallest first.
    pub thumbnails: Vec<(u32, String)>,
    /// The cover itself, when it is on this phone.
    pub original: Option<String>,
    /// The cover's size in pixels.
    pub size: ImageSizeDto,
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
            size: artwork.size.into(),
        }
    }
}

/// `tape_app::ImageSize`: an image's size in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageSizeDto {
    pub width: u32,
    pub height: u32,
}

impl From<ImageSize> for ImageSizeDto {
    fn from(size: ImageSize) -> Self {
        Self {
            width: size.width,
            height: size.height,
        }
    }
}
