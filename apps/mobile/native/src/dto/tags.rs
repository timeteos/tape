use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use tape_app::{TagViewModel, TagsViewModel};
use tape_core::TagId;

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
        }
    }
}

impl TagDto {
    fn new(value: TagViewModel, selected_tags: Option<&HashSet<TagId>>) -> Self {
        let selected = selected_tags.is_some_and(|tags| tags.contains(&value.id));
        Self {
            id: value.id.0,
            name: value.name,
            last_used: 0,
            track_count: 0,
            selected,
        }
    }
}
