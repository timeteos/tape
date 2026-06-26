use serde::{Deserialize, Serialize};
use tape_app::{AppView, StateView};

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

impl TryFrom<StateView> for AppStateDto {
    type Error = crate::MobileBridgeError;

    fn try_from(value: StateView) -> MobileBridgeResult<Self> {
        match value {
            StateView::Loading(message) => Ok(Self::Error(StatusDto {
                last_error: Some(message.view),
            })),
            StateView::Error(error) => Ok(Self::Error(StatusDto {
                last_error: Some(error),
            })),
            StateView::Setup(setup) => Ok(Self::Setup(SetupDto {
                device_name: setup.views.device_name,
                device_id: setup.views.device_id,
                replication: setup.views.replication.view.try_into()?,
            })),
            StateView::App(app) => Ok(Self::Home(app.views.try_into()?)),
        }
    }
}

impl TryFrom<AppView> for AppDto {
    type Error = crate::MobileBridgeError;

    fn try_from(value: AppView) -> MobileBridgeResult<Self> {
        Ok(Self {
            player: value.player.view.map(PlayerDto::from),
            library: value.catalog.view.try_into()?,
            tracklist: value.tracklist.view.try_into()?,
            search: value.search.view.into(),
            tags: value.tags.view.into(),
            library_info: value.library_info.view.try_into()?,
        })
    }
}
