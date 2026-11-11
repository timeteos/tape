use serde::{Deserialize, Serialize};
use tape_app::{AppView, StateView, StatusViewModel};

use crate::{
    MobileBridgeResult,
    dto::{
        DownloadsDto, LibraryInfoDto, LibraryViewDto, PlayerDto, SearchDto, StatusDto, TagsDto,
        TracklistDto,
    },
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "state", content = "app")]
pub enum AppStateDto {
    Error(StatusDto),
    Setup(SetupDto),
    Home(Box<AppDto>),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetupDto {
    pub device_name: String,
    pub device_id: String,
    pub status: StatusDto,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NotificationSettingsDto {
    pub permission: String,
    pub pending: bool,
    pub download_errors: bool,
    pub now_playing: bool,
}

/// The app's views. Each field is sent again alone when it changes
/// (`crate::observer`), under its name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppDto {
    pub notification_settings: NotificationSettingsDto,
    pub player: Option<PlayerDto>,
    pub library: LibraryViewDto,
    pub tracklist: TracklistDto,
    pub search: SearchDto,
    pub tags: TagsDto,
    pub library_info: LibraryInfoDto,
    pub downloads: DownloadsDto,
    pub status: StatusDto,
}

impl TryFrom<StateView> for AppStateDto {
    type Error = crate::MobileBridgeError;

    fn try_from(value: StateView) -> MobileBridgeResult<Self> {
        match value {
            StateView::Loading(message) => Ok(Self::Error(StatusDto {
                last_error: Some(message),
            })),
            StateView::Error(error) => Ok(Self::Error(StatusDto {
                last_error: Some(error),
            })),
            StateView::Setup(setup) => Ok(Self::Setup(SetupDto {
                device_name: setup.views.device_name,
                device_id: setup.views.device_id,
                status: setup.views.status.view.into(),
            })),
            StateView::App(app) => Ok(Self::Home(Box::new(app.views.try_into()?))),
        }
    }
}

impl From<&StatusViewModel> for NotificationSettingsDto {
    fn from(status: &StatusViewModel) -> Self {
        Self {
            permission: match status.notification_permission {
                tape_app::NotificationPermission::Granted => "granted",
                tape_app::NotificationPermission::NotRequired => "notRequired",
                tape_app::NotificationPermission::NotDetermined => "notDetermined",
                tape_app::NotificationPermission::Denied => "denied",
                tape_app::NotificationPermission::Unsupported => "unsupported",
                tape_app::NotificationPermission::Unknown => "unknown",
            }
            .into(),
            pending: status.notification_permission_pending,
            download_errors: status.notification_preferences.download_errors,
            now_playing: status.notification_preferences.now_playing,
        }
    }
}

impl TryFrom<AppView> for AppDto {
    type Error = crate::MobileBridgeError;

    fn try_from(value: AppView) -> MobileBridgeResult<Self> {
        Ok(Self {
            notification_settings: (&value.status.view).into(),
            player: value.player.view.map(PlayerDto::from),
            library: value.catalog.view.try_into()?,
            tracklist: value.tracklist.view.try_into()?,
            search: value.search_palette.view.into(),
            tags: value.tags.view.into(),
            downloads: value.library_info.view.downloads.clone().into(),
            library_info: value.library_info.view.try_into()?,
            status: value.status.view.into(),
        })
    }
}

#[cfg(test)]
mod tests;
