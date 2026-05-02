use serde::{Deserialize, Serialize};
use tape_app::{TagViewModel, TagsViewModel};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TagDto {
    pub id: String,
    pub name: String,
    pub last_used: u64,
    pub track_count: u32,
    pub selected: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TagsDto {
    pub tags: Vec<TagDto>,
    pub has_active_filter: bool,
}

impl From<TagsViewModel> for TagsDto {
    fn from(value: TagsViewModel) -> Self {
        Self {
            tags: value.tags.into_iter().map(TagDto::from).collect(),
            has_active_filter: value.has_active_filter,
        }
    }
}

impl From<TagViewModel> for TagDto {
    fn from(value: TagViewModel) -> Self {
        Self {
            id: value.id.0,
            name: value.name,
            last_used: value.last_used,
            track_count: value.track_count,
            selected: value.selected,
        }
    }
}
