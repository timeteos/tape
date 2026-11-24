use serde::{Deserialize, Serialize};
use tape_app::{
    DatedAlbumViewModel, HomeViewModel, PlayedArtistViewModel, PlayedItem, PlayedViewModel,
};

use crate::dto::{AlbumRowDto, CollectionFilesDto, TagSummaryDto};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HomeDto {
    pub played: Vec<PlayedDto>,
    pub added: Vec<DatedAlbumDto>,
    pub forgotten: Vec<DatedAlbumDto>,
    pub tags: Vec<TagSummaryDto>,
    pub library_is_empty: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayedDto {
    pub at_ms: i64,
    pub item: PlayedItemDto,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum PlayedItemDto {
    Album { album: AlbumRowDto },
    Artist { artist: PlayedArtistDto },
    Tag { tag: TagSummaryDto },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayedArtistDto {
    pub artist_id: String,
    pub artist_name: String,
    pub artwork_path: Option<String>,
    pub files: CollectionFilesDto,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DatedAlbumDto {
    pub at_ms: i64,
    pub album: AlbumRowDto,
}

impl From<HomeViewModel> for HomeDto {
    fn from(value: HomeViewModel) -> Self {
        Self {
            played: value.played.into_iter().map(PlayedDto::from).collect(),
            added: value.added.into_iter().map(DatedAlbumDto::from).collect(),
            forgotten: value
                .forgotten
                .into_iter()
                .map(DatedAlbumDto::from)
                .collect(),
            tags: value.tags.into_iter().map(TagSummaryDto::from).collect(),
            library_is_empty: value.library_is_empty,
        }
    }
}

impl From<PlayedViewModel> for PlayedDto {
    fn from(value: PlayedViewModel) -> Self {
        let item = match value.item {
            PlayedItem::Album(album) => PlayedItemDto::Album {
                album: album.into(),
            },
            PlayedItem::Artist(PlayedArtistViewModel {
                id,
                name,
                artwork_path,
                files,
            }) => PlayedItemDto::Artist {
                artist: PlayedArtistDto {
                    artist_id: id.0,
                    artist_name: name,
                    artwork_path: artwork_path.map(|path| path.display().to_string()),
                    files: files.into(),
                },
            },
            PlayedItem::Tag(tag) => PlayedItemDto::Tag { tag: tag.into() },
        };
        Self {
            at_ms: value.at_ms,
            item,
        }
    }
}

impl From<DatedAlbumViewModel> for DatedAlbumDto {
    fn from(value: DatedAlbumViewModel) -> Self {
        Self {
            at_ms: value.at_ms,
            album: value.album.into(),
        }
    }
}
