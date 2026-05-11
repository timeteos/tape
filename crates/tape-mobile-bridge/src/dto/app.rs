use serde::{Deserialize, Serialize};
use tape_app::{AppViewModel, StartupState};

use crate::{
    MobileBridgeResult,
    dto::{LibraryInfoDto, LibraryViewDto, PlayerDto, SearchBarDto, TagsDto, TracklistDto},
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "state", content = "app")]
pub enum StartupStateDto {
    Empty,
    Full(AppDto),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppDto {
    pub player: Option<PlayerDto>,
    pub library: LibraryViewDto,
    pub tracklist: TracklistDto,
    pub search: SearchBarDto,
    pub tags: TagsDto,
    pub library_info: LibraryInfoDto,
}

impl TryFrom<StartupState> for StartupStateDto {
    type Error = crate::MobileBridgeError;

    fn try_from(value: StartupState) -> MobileBridgeResult<Self> {
        match value {
            StartupState::Empty => Ok(Self::Empty),
            StartupState::Full(value) => Ok(Self::Full(value.try_into()?)),
        }
    }
}

impl TryFrom<AppViewModel> for AppDto {
    type Error = crate::MobileBridgeError;

    fn try_from(value: AppViewModel) -> MobileBridgeResult<Self> {
        Ok(Self {
            player: value.player.map(PlayerDto::from),
            library: value.library.try_into()?,
            tracklist: value.tracklist.try_into()?,
            search: value.search.into(),
            tags: value.tags.into(),
            library_info: value.library_info.try_into()?,
        })
    }
}
