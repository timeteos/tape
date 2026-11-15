use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use tape_app::{TagViewModel, TagsViewModel};
use tape_core::TagId;

use crate::dto::CollectionFilesDto;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TagDto {
    pub description: Option<String>,
    pub image_uri: Option<String>,
    pub id: String,
    pub name: String,
    pub selected: bool,
    /// The tracks carrying it.
    pub files: CollectionFilesDto,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TagsDto {
    pub tags: Vec<TagDto>,
    pub has_active_filter: bool,
    /// The whole library's.
    pub library_files: CollectionFilesDto,
}

impl From<TagsViewModel> for TagsDto {
    fn from(value: TagsViewModel) -> Self {
        let selected_tags = value
            .selected_tags
            .clone()
            .map(|tags| tags.into_iter().collect::<HashSet<_>>());

        Self {
            tags: value
                .tags
                .into_iter()
                .map(|tag| TagDto::new(tag, selected_tags.as_ref()))
                .collect(),
            has_active_filter: value.selected_tags.is_some(),
            library_files: value.library_files.into(),
        }
    }
}

impl TagDto {
    fn new(value: TagViewModel, selected_tags: Option<&HashSet<TagId>>) -> Self {
        let selected = selected_tags.is_some_and(|tags| tags.contains(&value.id));
        Self {
            id: value.id.0,
            description: value.description,
            image_uri: value
                .image_path
                .map(|path| format!("file://{}", path.display())),
            name: value.name,
            selected,
            files: value.files.into(),
        }
    }
}
