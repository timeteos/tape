use serde::{Deserialize, Serialize};
use tape_app::AppViewModel;

use crate::{
    MobileBridgeResult,
    dto::{
        LibraryInfoDto, LibraryViewDto, PlayerDto, ReplicationViewDto, SearchBarDto, StatusDto,
        TagsDto, TracklistDto,
    },
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppDto {
    pub player: Option<PlayerDto>,
    pub library: LibraryViewDto,
    pub tracklist: TracklistDto,
    pub search: SearchBarDto,
    pub tags: TagsDto,
    pub status: StatusDto,
    pub replication: ReplicationViewDto,
    pub library_info: LibraryInfoDto,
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
            status: value.status.into(),
            replication: value.replication.try_into()?,
            library_info: value.library_info.into(),
        })
    }
}
