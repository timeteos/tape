use serde::{Deserialize, Serialize};
use tape_app::SearchPaletteViewModel;

/// The search palette's last answer, as the desktop gets it: `query` is the
/// text it answers, so a screen ignores it while another text is typed.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchDto {
    pub query: String,
    pub artists: Vec<SearchArtistDto>,
    pub albums: Vec<SearchAlbumDto>,
    pub tracks: Vec<SearchTrackDto>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchArtistDto {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchAlbumDto {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub artwork_path: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchTrackDto {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub artist_id: String,
    pub album_id: Option<String>,
    pub artwork_path: Option<String>,
}

impl From<SearchPaletteViewModel> for SearchDto {
    fn from(value: SearchPaletteViewModel) -> Self {
        let path = |path: Option<std::path::PathBuf>| path.map(|path| path.display().to_string());
        Self {
            query: value.query,
            artists: value
                .artists
                .into_iter()
                .map(|artist| SearchArtistDto {
                    id: artist.id.0,
                    name: artist.name,
                })
                .collect(),
            albums: value
                .albums
                .into_iter()
                .map(|album| SearchAlbumDto {
                    id: album.id.0,
                    title: album.title,
                    artist: album.artist,
                    artwork_path: path(album.artwork_path),
                })
                .collect(),
            tracks: value
                .tracks
                .into_iter()
                .map(|track| SearchTrackDto {
                    id: track.id.0,
                    title: track.title,
                    artist: track.artist,
                    artist_id: track.artist_id.0,
                    album_id: track.album_id.map(|id| id.0),
                    artwork_path: path(track.artwork_path),
                })
                .collect(),
        }
    }
}

#[cfg(test)]
mod tests;
