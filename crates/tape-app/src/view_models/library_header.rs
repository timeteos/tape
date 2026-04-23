use crate::LibraryGroupBy;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Group {
    Track { selected: bool },
    Album { selected: bool },
    Artist { selected: bool },
}

impl Group {
    pub fn selected(self) -> bool {
        match self {
            Self::Track { selected } | Self::Album { selected } | Self::Artist { selected } => {
                selected
            }
        }
    }

    pub fn kind(self) -> LibraryGroupBy {
        match self {
            Self::Track { .. } => LibraryGroupBy::Track,
            Self::Album { .. } => LibraryGroupBy::Album,
            Self::Artist { .. } => LibraryGroupBy::Artist,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LibraryHeaderViewModel {
    pub groups: [Group; 3],
}

impl Default for LibraryHeaderViewModel {
    fn default() -> Self {
        Self {
            groups: [
                Group::Track { selected: true },
                Group::Album { selected: false },
                Group::Artist { selected: false },
            ],
        }
    }
}
