use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use tape_app::{AutoDownload, TagViewModel, TagsViewModel, TrackTagsViewModel};
use tape_core::TagId;

use crate::dto::{ArtworkDto, CollectionFilesDto};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TagSummaryDto {
    pub description: Option<String>,
    pub artwork: Option<ArtworkDto>,
    pub id: String,
    pub name: String,
    /// The tracks carrying it.
    pub files: CollectionFilesDto,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TagDto {
    #[serde(flatten)]
    pub summary: TagSummaryDto,
    pub selected: bool,
    /// Whether this device automatically downloads tracks with this tag.
    pub auto_download: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TagsDto {
    pub reported_device: Option<String>,
    pub reported: std::collections::HashMap<String, u32>,
    pub tags: Vec<TagDto>,
    pub has_active_filter: bool,
    /// The whole library's.
    pub library_files: CollectionFilesDto,
    /// What automatic downloads keep, a track in two kept tags counted
    /// once; none when they keep nothing.
    pub kept_files: Option<CollectionFilesDto>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackTagsDto {
    pub track_id: Option<String>,
    pub tag_ids: Vec<String>,
}

impl From<TrackTagsViewModel> for TrackTagsDto {
    fn from(value: TrackTagsViewModel) -> Self {
        Self {
            track_id: value.track_id.map(|id| id.0),
            tag_ids: value.tag_ids.into_iter().map(|id| id.0).collect(),
        }
    }
}

impl TagsDto {
    pub(crate) fn new(value: TagsViewModel, auto_download: Option<&AutoDownload>) -> Self {
        let selected = value.request.selected_tags();
        let has_active_filter = selected.is_some();
        let selected_tags = selected.map(|tags| tags.iter().cloned().collect::<HashSet<_>>());

        Self {
            reported_device: value
                .reported
                .as_ref()
                .map(|(device, _)| device.to_string()),
            reported: value
                .reported
                .map(|(_, counts)| counts.into_iter().map(|(id, n)| (id.0, n)).collect())
                .unwrap_or_default(),
            tags: value
                .tags
                .into_iter()
                .map(|tag| TagDto::new(tag, selected_tags.as_ref(), auto_download))
                .collect(),
            has_active_filter,
            library_files: value.library_files.into(),
            kept_files: value.kept_files.map(Into::into),
        }
    }
}

impl TagDto {
    fn new(
        value: TagViewModel,
        selected_tags: Option<&HashSet<TagId>>,
        auto_download: Option<&AutoDownload>,
    ) -> Self {
        let selected = selected_tags.is_some_and(|tags| tags.contains(&value.id));
        let auto_download = auto_download.is_some_and(|choice| choice.keeps_tag(&value.id));
        Self {
            summary: value.into(),
            selected,
            auto_download,
        }
    }
}

impl From<TagViewModel> for TagSummaryDto {
    fn from(value: TagViewModel) -> Self {
        Self {
            id: value.id.0,
            description: value.description,
            artwork: value.artwork.as_ref().map(ArtworkDto::from),
            name: value.name,
            files: value.files.into(),
        }
    }
}
