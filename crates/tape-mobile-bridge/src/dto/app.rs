use serde::{Deserialize, Serialize};
use tape_app::{AppState, AppViewModel};

use crate::{
    MobileBridgeResult,
    dto::{
        LibraryInfoDto, LibraryViewDto, PlayerDto, ReplicationViewDto, SearchBarDto, StatusDto,
        TagsDto, TracklistDto,
    },
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "state", content = "app")]
pub enum AppStateDto {
    Error(StatusDto),
    Setup(SetupDto),
    Home(AppDto),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetupDto {
    pub device_name: String,
    pub device_id: String,
    pub replication: ReplicationViewDto,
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

impl TryFrom<AppState> for AppStateDto {
    type Error = crate::MobileBridgeError;

    fn try_from(value: AppState) -> MobileBridgeResult<Self> {
        match value {
            AppState::Error(status) => Ok(Self::Error(status.view.into())),
            AppState::Setup(setup) => Ok(Self::Setup(SetupDto {
                device_name: setup.device_name,
                device_id: setup.device_id,
                replication: setup.replication.view.try_into()?,
            })),
            AppState::Home(home) => Ok(Self::Home(home.root.view.try_into()?)),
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
