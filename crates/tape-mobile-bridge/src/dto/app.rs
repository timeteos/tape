use serde::{Deserialize, Serialize};
use tape_app::{AppState, AppViewModel};

use crate::{
    MobileBridgeResult,
    dto::{
        LibraryInfoDto, LibraryViewDto, PlayerDto, ReplicationViewDto, SearchBarDto, TagsDto,
        TracklistDto,
    },
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "state", content = "app")]
pub enum StartupStateDto {
    Empty,
    Setup(ReplicationViewDto),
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

impl TryFrom<AppState> for StartupStateDto {
    type Error = crate::MobileBridgeError;

    fn try_from(value: AppState) -> MobileBridgeResult<Self> {
        match value {
            AppState::Error(status) => {
                let _ = status;
                Ok(Self::Empty)
            }
            AppState::Setup(setup) => Ok(Self::Setup(setup.replication.view.try_into()?)),
            AppState::Home(home) => Ok(Self::Full(home.root.view.try_into()?)),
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
