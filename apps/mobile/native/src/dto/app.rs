use serde::{Deserialize, Serialize};
use tape_app::{AppView, StateView};

use crate::{
    MobileBridgeResult,
    dto::{LibraryInfoDto, LibraryViewDto, PlayerDto, SearchDto, StatusDto, TagsDto, TracklistDto},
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

impl TryFrom<AppView> for AppDto {
    type Error = crate::MobileBridgeError;

    fn try_from(value: AppView) -> MobileBridgeResult<Self> {
        Ok(Self {
            notification_settings: NotificationSettingsDto {
                permission: match value.status.view.notification_permission {
                    tape_app::NotificationPermission::Granted => "granted",
                    tape_app::NotificationPermission::NotRequired => "notRequired",
                    tape_app::NotificationPermission::NotDetermined => "notDetermined",
                    tape_app::NotificationPermission::Denied => "denied",
                    tape_app::NotificationPermission::Unsupported => "unsupported",
                    tape_app::NotificationPermission::Unknown => "unknown",
                }
                .into(),
                pending: value.status.view.notification_permission_pending,
                download_errors: value.status.view.notification_preferences.download_errors,
                now_playing: value.status.view.notification_preferences.now_playing,
            },
            player: value.player.view.map(PlayerDto::from),
            library: value.catalog.view.try_into()?,
            tracklist: value.tracklist.view.try_into()?,
            search: value.search_palette.view.into(),
            tags: value.tags.view.into(),
            library_info: value.library_info.view.try_into()?,
            status: value.status.view.into(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn library_info_exposes_download_progress_and_failure() {
        let info = tape_app::LibraryInfoViewModel {
            downloads: tape_app::DownloadsViewModel {
                remaining: 3,
                running: vec![tape_app::RunningFile {
                    blob: tape_core::BlobId("blake3:00".into()),
                    title: "Song".into(),
                    received: 10,
                    size: 20,
                }],
                done: 4,
                failures: vec![tape_app::FailedFile {
                    blob: tape_core::BlobId("blake3:01".into()),
                    title: "Other".into(),
                    reason: "peer unavailable".into(),
                }],
                ..Default::default()
            },
            ..Default::default()
        };
        let json = serde_json::to_value(LibraryInfoDto::try_from(info).unwrap()).unwrap();
        assert_eq!(json["downloads"]["waiting"], 2);
        assert_eq!(json["downloads"]["running"], 1);
        assert_eq!(json["downloads"]["done"], 4);
        assert_eq!(json["downloads"]["lastError"], "peer unavailable");
    }

    #[test]
    fn downloaded_files_have_the_mobile_playable_availability() {
        use crate::dto::TrackAvailabilityDto;
        assert_eq!(
            serde_json::to_value(TrackAvailabilityDto::from(tape_app::FileStatus::Local(
                "/files/a.wav".into()
            )))
            .unwrap(),
            "readyLocal"
        );
        assert_eq!(
            serde_json::to_value(TrackAvailabilityDto::from(
                tape_app::FileStatus::Downloading
            ))
            .unwrap(),
            "downloading"
        );
        for other in [
            tape_app::FileStatus::Remote,
            tape_app::FileStatus::Missing,
            tape_app::FileStatus::Failed("cut".into()),
        ] {
            assert_ne!(
                TrackAvailabilityDto::from(other),
                TrackAvailabilityDto::ReadyLocal
            );
        }
    }
}
