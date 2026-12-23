use serde::{Deserialize, Serialize};
use tape_app::{AppView, JoiningViewModel, NotificationPreferences, StateView, StatusViewModel};

use crate::{
    MobileBridgeResult,
    dto::{
        DetailDto, DownloadsDto, LibraryInfoDto, LibraryViewDto, NavigationDto, PlayerDto,
        RailRowDto, RankingDto, SearchDto, StatusDto, TagsDto, TrackTagsDto, TracklistDto,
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
pub struct SetupErrorDto {
    pub title: String,
    pub detail: String,
    pub wrong_code: bool,
}

impl From<tape_app::ErrorNotice> for SetupErrorDto {
    fn from(value: tape_app::ErrorNotice) -> Self {
        Self {
            title: value.title,
            detail: value.detail,
            wrong_code: value.wrong_code,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OnboardingDto {
    pub device_name: String,
    pub device_id: String,
    pub error: Option<SetupErrorDto>,
    pub activity: SetupActivityDto,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    tag = "kind"
)]
pub enum SetupActivityDto {
    Idle,
    Pairing,
    Syncing { received: u64, to_receive: u64 },
    Synced,
    Opening,
}

impl From<JoiningViewModel> for SetupActivityDto {
    fn from(value: JoiningViewModel) -> Self {
        match value {
            JoiningViewModel::Idle => Self::Idle,
            JoiningViewModel::Pairing => Self::Pairing,
            JoiningViewModel::Syncing {
                received,
                to_receive,
            } => Self::Syncing {
                received,
                to_receive,
            },
            JoiningViewModel::Synced => Self::Synced,
            JoiningViewModel::Opening => Self::Opening,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NotificationSettingsDto {
    pub permission: String,
    pub pending: bool,
    pub download_errors: bool,
}

/// The theme this device chose (`tape_app::ThemeChoice`, the desktop's
/// setting): the system's appearance, or always light or dark.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ThemeDto {
    System,
    Light,
    Dark,
}

impl From<tape_app::ThemeChoice> for ThemeDto {
    fn from(value: tape_app::ThemeChoice) -> Self {
        match value {
            tape_app::ThemeChoice::System => Self::System,
            tape_app::ThemeChoice::Light => Self::Light,
            tape_app::ThemeChoice::Dark => Self::Dark,
        }
    }
}

impl From<ThemeDto> for tape_app::ThemeChoice {
    fn from(value: ThemeDto) -> Self {
        match value {
            ThemeDto::System => Self::System,
            ThemeDto::Light => Self::Light,
            ThemeDto::Dark => Self::Dark,
        }
    }
}

/// The edge of a listing that holds the scrollbar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum RailSideDto {
    Left,
    Right,
}

impl From<tape_app::RailSide> for RailSideDto {
    fn from(value: tape_app::RailSide) -> Self {
        match value {
            tape_app::RailSide::Left => Self::Left,
            tape_app::RailSide::Right => Self::Right,
        }
    }
}

impl From<RailSideDto> for tape_app::RailSide {
    fn from(value: RailSideDto) -> Self {
        match value {
            RailSideDto::Left => Self::Left,
            RailSideDto::Right => Self::Right,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AvailabilityDto {
    device: String,
    blobs: std::collections::HashMap<String, bool>,
    albums: std::collections::HashMap<String, u32>,
    artists: std::collections::HashMap<String, u32>,
}
impl AvailabilityDto {
    pub fn of(view: &tape_app::CatalogViewModel) -> Option<Self> {
        let r = view.availability()?;
        Some(Self {
            device: r.device.to_string(),
            blobs: r.blobs.iter().map(|b| (b.to_text(), true)).collect(),
            albums: r.albums.iter().map(|(k, v)| (k.0.clone(), *v)).collect(),
            artists: r.artists.iter().map(|(k, v)| (k.0.clone(), *v)).collect(),
        })
    }
}

/// The app's views. Each field is sent again alone when it changes
/// (`crate::observer`), under its name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppDto {
    pub remote: tape_app::RemoteStatus,
    pub availability: Option<AvailabilityDto>,
    pub notification_settings: NotificationSettingsDto,
    pub auto_download_library: bool,
    pub auto_download_margin_bytes: u64,
    pub volume_normalization: bool,
    /// Duels draw only tracks on this phone.
    pub duel_local_only: bool,
    /// The device sends the telemetry ping.
    pub telemetry: bool,
    pub theme: ThemeDto,
    pub rail_side: RailSideDto,
    pub player: Option<PlayerDto>,
    pub library: LibraryViewDto,
    /// Every stack of pages and the one shown (ADR 0016).
    pub navigation: NavigationDto,
    /// The album or artist on top of the stack shown, once loaded.
    pub detail: Option<DetailDto>,
    pub rail_rows: Vec<RailRowDto>,
    pub tracklist: TracklistDto,
    pub search: SearchDto,
    pub tags: TagsDto,
    pub track_tags: TrackTagsDto,
    pub library_info: LibraryInfoDto,
    pub downloads: DownloadsDto,
    /// A duel and the tracks ranked by their Elo ratings.
    pub ranking: RankingDto,
    pub status: StatusDto,
}

impl TryFrom<StateView> for AppStateDto {
    type Error = crate::MobileBridgeError;

    fn try_from(value: StateView) -> MobileBridgeResult<Self> {
        match value {
            StateView::Loading => Ok(Self::Loading),
            StateView::Error(error) => Ok(Self::Error(StatusDto {
                last_error: Some(error),
                error_notice: None,
                share: None,
            })),
            StateView::Onboarding(onboarding) => {
                let error = onboarding
                    .views
                    .status
                    .view
                    .last_error
                    .as_ref()
                    .map(|error| error.onboarding_notice().into());
                Ok(Self::Onboarding(OnboardingDto {
                    device_name: onboarding.views.device_name,
                    device_id: onboarding.views.device_id,
                    error,
                    activity: onboarding.views.joining.view.into(),
                }))
            }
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
        }
    }
}

impl TryFrom<AppView> for AppDto {
    type Error = crate::MobileBridgeError;

    fn try_from(value: AppView) -> MobileBridgeResult<Self> {
        let settings = &value.settings.view;
        let remote = value.remote.view;
        let selected = remote.status.device.is_some();
        Ok(Self {
            notification_settings: NotificationSettingsDto::new(
                &value.status.view,
                settings.notifications,
            ),
            auto_download_library: settings
                .auto_downloads
                .get(&value.library_info.view.library_id)
                == Some(&tape_app::AutoDownload::All),
            auto_download_margin_bytes: settings.auto_download_margin_bytes,
            volume_normalization: settings.volume_normalization,
            duel_local_only: settings.duel_local_only,
            telemetry: settings.telemetry,
            theme: settings.theme.into(),
            rail_side: settings.rail_side.into(),
            remote: remote.status,
            availability: AvailabilityDto::of(&value.catalog.view),
            player: if selected {
                remote.player
            } else {
                value.player.view
            }
            .map(PlayerDto::from),
            rail_rows: RailRowDto::of(&value.catalog.view)?,
            library: LibraryViewDto::new(value.catalog.view, value.tags.view.local_only)?,
            navigation: value.navigation.view.into(),
            detail: value.detail.view.map(DetailDto::try_from).transpose()?,
            tracklist: if selected {
                remote.tracklist
            } else {
                value.tracklist.view
            }
            .try_into()?,
            search: value.search_palette.view.into(),
            tags: TagsDto::new(
                value.tags.view,
                settings
                    .auto_downloads
                    .get(&value.library_info.view.library_id),
            ),
            track_tags: value.track_tags.view.into(),
            downloads: value.downloads.view.clone().into(),
            library_info: value.library_info.view.try_into()?,
            ranking: value.ranking.view.into(),
            status: value.status.view.into(),
        })
    }
}

#[cfg(test)]
mod tests;
