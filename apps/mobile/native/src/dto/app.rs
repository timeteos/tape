use serde::{Deserialize, Serialize};
use tape_app::{AppView, NotificationPreferences, StateView, StatusViewModel};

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
    /// The app is opening: `{"state": "loading"}`.
    Loading,
    Error(StatusDto),
    #[serde(rename = "setup")]
    Onboarding(OnboardingDto),
    Home(Box<AppDto>),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OnboardingDto {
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
            StateView::Loading => Ok(Self::Loading),
            StateView::Error(error) => Ok(Self::Error(StatusDto {
                last_error: Some(error),
            })),
            StateView::Onboarding(onboarding) => Ok(Self::Onboarding(OnboardingDto {
                device_name: onboarding.views.device_name,
                device_id: onboarding.views.device_id,
                status: onboarding.views.status.view.into(),
            })),
            StateView::App(app) => Ok(Self::Home(Box::new(app.views.try_into()?))),
        }
    }
}

impl NotificationSettingsDto {
    pub(crate) fn new(status: &StatusViewModel, preferences: NotificationPreferences) -> Self {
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
            download_errors: preferences.download_errors,
            now_playing: preferences.now_playing,
        }
    }
}

impl TryFrom<AppView> for AppDto {
    type Error = crate::MobileBridgeError;

    fn try_from(value: AppView) -> MobileBridgeResult<Self> {
        Ok(Self {
            notification_settings: NotificationSettingsDto::new(
                &value.status.view,
                value.settings.view.notifications,
            ),
            player: value.player.view.map(PlayerDto::from),
            library: value.catalog.view.try_into()?,
            tracklist: value.tracklist.view.try_into()?,
            search: value.search_palette.view.into(),
            tags: value.tags.view.into(),
            downloads: value.downloads.view.clone().into(),
            library_info: value.library_info.view.try_into()?,
            status: value.status.view.into(),
        })
    }
}

#[cfg(test)]
mod tests;
