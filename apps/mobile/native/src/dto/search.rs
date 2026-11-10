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
mod tests {
    use super::*;
    use tape_app::{SearchAlbumViewModel, SearchArtistViewModel, SearchTrackViewModel};

    #[test]
    fn the_answer_keeps_its_query_ids_and_order() {
        let view = SearchPaletteViewModel {
            query: "bjo".into(),
            artists: vec![SearchArtistViewModel {
                id: "artist:Björk".into(),
                name: "Björk".into(),
            }],
            albums: vec![SearchAlbumViewModel {
                id: "Björk\0Post".into(),
                title: "Post".into(),
                artist: "Björk".into(),
                artwork_path: Some("/cache/a.jpg".into()),
            }],
            tracks: vec![
                SearchTrackViewModel {
                    id: "1:1".into(),
                    title: "Army of Me".into(),
                    artist: "Björk".into(),
                    artist_id: "artist:Björk".into(),
                    album_id: Some("Björk\0Post".into()),
                    artwork_path: None,
                },
                SearchTrackViewModel {
                    id: "1:2".into(),
                    title: "Single".into(),
                    artist: "Björk".into(),
                    artist_id: "artist:Björk".into(),
                    album_id: None,
                    artwork_path: None,
                },
            ],
        };
        let json = serde_json::to_value(SearchDto::from(view)).unwrap();
        assert_eq!(json["query"], "bjo");
        assert_eq!(json["artists"][0]["id"], "artist:Björk");
        assert_eq!(json["albums"][0]["artworkPath"], "/cache/a.jpg");
        assert_eq!(json["tracks"][0]["albumId"], "Björk\0Post");
        assert_eq!(json["tracks"][1]["albumId"], serde_json::Value::Null);
        assert_eq!(json["tracks"][1]["artistId"], "artist:Björk");
    }
}
