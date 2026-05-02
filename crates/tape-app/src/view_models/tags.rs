use tape_core::TagId;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TagViewModel {
    pub id: TagId,
    pub name: String,
    pub last_used: u64,
    pub track_count: u32,
    pub selected: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TagsViewModel {
    pub tags: Vec<TagViewModel>,
    /// True when at least one tag is explicitly selected (i.e. `selected_tags` is non-empty).
    pub has_active_filter: bool,
}
