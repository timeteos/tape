use serde::{Deserialize, Serialize};
use tape_app::{SearchPaletteViewModel, SearchResultViewModel};

use crate::dto::{ArtistLinkDto, ArtworkDto};

/// The search palette's last answer, as the desktop gets it: `query` is the
/// text it answers, so a screen ignores it while another text is typed.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchDto {
    pub query: String,
    pub results: Vec<SearchResultDto>,
    pub history: Vec<SearchResultDto>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum SearchResultDto {
    Artist(SearchArtistDto),
    Album(SearchAlbumDto),
    Track(SearchTrackDto),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchArtistDto {
    pub id: String,
    pub name: String,
    pub artwork: Option<ArtworkDto>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchAlbumDto {
    pub playable_on: Option<String>,
    pub id: String,
    pub title: String,
    pub artist: String,
    pub year: Option<u32>,
    pub artwork: Option<ArtworkDto>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchTrackDto {
    pub playable_on: Option<String>,
    pub id: String,
    pub title: String,
    pub artist: String,
    pub artists: Vec<ArtistLinkDto>,
    pub album_id: String,
    pub album: Option<String>,
    pub duration_seconds: u32,
    pub artwork: Option<ArtworkDto>,
    /// Its audio file is on this phone: it can be queued.
    pub local: bool,
}

fn result_dto(hit: SearchResultViewModel) -> SearchResultDto {
    let artwork = |artwork: Option<tape_app::Artwork>| artwork.as_ref().map(ArtworkDto::from);
    match hit {
        SearchResultViewModel::Artist(artist) => SearchResultDto::Artist(SearchArtistDto {
            id: artist.id.0,
            name: artist.name,
            artwork: artwork(artist.artwork),
        }),
        SearchResultViewModel::Album(album) => SearchResultDto::Album(SearchAlbumDto {
            playable_on: album.playable_on.map(|id| id.to_string()),
            id: album.id.0,
            title: album.title,
            artist: album.artist,
            year: album.year,
            artwork: artwork(album.artwork),
        }),
        SearchResultViewModel::Track(track) => SearchResultDto::Track(SearchTrackDto {
            playable_on: track.playable_on.map(|id| id.to_string()),
            id: track.id.0,
            title: track.title,
            artist: track.artist,
            artists: track.artists.into_iter().map(Into::into).collect(),
            album_id: track.album_id.0,
            album: track.album,
            duration_seconds: track.duration_seconds,
            artwork: artwork(track.artwork),
            local: track.local,
        }),
    }
}

impl From<SearchPaletteViewModel> for SearchDto {
    fn from(value: SearchPaletteViewModel) -> Self {
        Self {
            query: value.query,
            results: value.results.into_iter().map(result_dto).collect(),
            history: value.history.into_iter().map(result_dto).collect(),
        }
    }
}

#[cfg(test)]
mod tests;
