//! Local preferences shared by onboarding and every library on one device.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Deserializer, Serialize, Serializer, de::DeserializeOwned};
use tape_core::{LibraryId, SortOrder, TagId, TrackSort};

use crate::{AlbumSortSpec, GroupBy, TagSelection, TrackSortSpec};

const SETTINGS_VERSION: u32 = 4;

#[derive(Serialize, Deserialize)]
struct SettingsEnvelope<T> {
    version: u32,
    settings: T,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceSettings {
    pub theme: ThemeChoice,
    pub row_density: RowDensity,
    pub text_size: TextSize,
    pub columns: TrackColumns,
    pub rail_side: RailSide,
    /// The desktop sidebar's width in pixels; the desktop bounds it.
    pub sidebar_width: u16,
    /// The player shows the current track's format, sample rate and bitrate.
    pub player_file_info: bool,
    /// Open albums and artists beside the listing on desktop.
    pub side_panel: bool,
    /// Saved desktop side panel width in pixels.
    pub side_panel_width: u16,
    /// Loud albums play quieter, so every album sounds about as loud (ADR 0007).
    pub volume_normalization: bool,
    /// Duels draw only tracks whose file is on this device.
    pub duel_local_only: bool,
    pub notifications: NotificationPreferences,
    /// Send a ping to Tape's developers at startup: build, system and counts
    /// (`crate::telemetry`).
    pub telemetry: bool,
    /// Auto-downloads stop before free space falls under this (5 GB by default).
    pub auto_download_margin_bytes: u64,
    pub all_music_group_by: GroupBy,
    #[serde(deserialize_with = "deserialize_track_sort")]
    pub all_music_track_sort: Option<TrackSortSpec>,
    #[serde(deserialize_with = "deserialize_sort")]
    pub all_music_album_sort: Option<AlbumSortSpec>,
    #[serde(
        serialize_with = "serialize_tag_sorts",
        deserialize_with = "deserialize_tag_sorts"
    )]
    pub(crate) tag_sorts: BTreeMap<TagSelection, TrackSortSpec>,
    /// What this device keeps of each library. A library it keeps nothing of
    /// has no entry.
    pub auto_downloads: BTreeMap<LibraryId, AutoDownload>,
}

/// The tracks of one library that this device downloads by itself (ADR 0005,
/// "Automatic downloads").
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AutoDownload {
    /// Every track.
    All,
    /// The tracks carrying any of these tags. Never empty: choosing no tag is
    /// no entry at all.
    Tags(BTreeSet<TagId>),
}

impl AutoDownload {
    /// Whether this choice keeps the tracks of `tag` because of that tag.
    pub fn keeps_tag(&self, tag: &TagId) -> bool {
        matches!(self, Self::Tags(tags) if tags.contains(tag))
    }
}

impl Default for DeviceSettings {
    fn default() -> Self {
        Self {
            theme: ThemeChoice::default(),
            row_density: RowDensity::default(),
            text_size: TextSize::default(),
            columns: TrackColumns::default(),
            rail_side: RailSide::default(),
            sidebar_width: 240,
            player_file_info: true,
            side_panel: true,
            side_panel_width: 420,
            volume_normalization: true,
            duel_local_only: false,
            notifications: NotificationPreferences::default(),
            telemetry: true,
            auto_download_margin_bytes: 5_000_000_000,
            all_music_group_by: GroupBy::default(),
            all_music_track_sort: None,
            all_music_album_sort: None,
            tag_sorts: BTreeMap::new(),
            auto_downloads: BTreeMap::new(),
        }
    }
}

impl DeviceSettings {
    /// The stored settings, or the defaults if they cannot be read (another
    /// version, or broken). Telemetry then stays off: the user may have
    /// turned it off, and the defaults must not send a ping without consent.
    pub(crate) fn decode(json: &str) -> Self {
        let result = serde_json::from_str::<SettingsEnvelope<serde_json::Value>>(json).and_then(
            |envelope| {
                if envelope.version == SETTINGS_VERSION {
                    serde_json::from_value(envelope.settings)
                } else {
                    log::warn!(
                        "unsupported device settings version {} (expected {SETTINGS_VERSION})",
                        envelope.version
                    );
                    Ok(Self::unreadable())
                }
            },
        );
        result.unwrap_or_else(|error| {
            log::warn!("cannot decode device settings: {error}");
            Self::unreadable()
        })
    }

    fn unreadable() -> Self {
        Self {
            telemetry: false,
            ..Self::default()
        }
    }

    pub(crate) fn encode(&self) -> serde_json::Result<String> {
        serde_json::to_string(&SettingsEnvelope {
            version: SETTINGS_VERSION,
            settings: self,
        })
    }
}

fn deserialize_sort<'de, D, K, const N: usize>(
    deserializer: D,
) -> Result<Option<[SortOrder<K>; N]>, D::Error>
where
    D: Deserializer<'de>,
    K: PartialEq,
    [SortOrder<K>; N]: DeserializeOwned,
{
    let value = serde_json::Value::deserialize(deserializer)?;
    let sort: [SortOrder<K>; N] = match serde_json::from_value(value) {
        Ok(sort) => sort,
        Err(_) => return Ok(None),
    };
    let unique = sort
        .iter()
        .enumerate()
        .all(|(index, order)| sort[..index].iter().all(|other| other.sort != order.sort));
    Ok(unique.then_some(sort))
}

fn deserialize_track_sort<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<TrackSortSpec>, D::Error> {
    Ok(deserialize_sort(deserializer)?.filter(|sort| {
        sort.iter()
            .all(|by| by.sort != TrackSort::TagOrder || by.ascending)
    }))
}

fn serialize_tag_sorts<S: Serializer>(
    sorts: &BTreeMap<TagSelection, TrackSortSpec>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.collect_seq(sorts)
}

fn deserialize_tag_sorts<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<BTreeMap<TagSelection, TrackSortSpec>, D::Error> {
    Ok(
        Vec::<(TagSelection, serde_json::Value)>::deserialize(deserializer)?
            .into_iter()
            .filter_map(|(key, value)| {
                deserialize_track_sort(value)
                    .ok()
                    .flatten()
                    .map(|sort| (key, sort))
            })
            .collect(),
    )
}

/// An edit applied to the latest device settings.
#[derive(Debug, Clone, Copy)]
pub enum DeviceSettingsChange {
    SetTheme(ThemeChoice),
    SetRowDensity(RowDensity),
    SetTextSize(TextSize),
    SetTrackColumn { column: TrackColumn, visible: bool },
    SetRailSide(RailSide),
    SetSidebarWidth(u16),
    SetPlayerFileInfo(bool),
    SetSidePanel(bool),
    SetSidePanelWidth(u16),
    SetVolumeNormalization(bool),
    SetDuelLocalOnly(bool),
    SetTelemetry(bool),
    SetAutoDownloadMargin(u64),
    SetDownloadErrorNotifications(bool),
    SetNowPlayingNotifications(bool),
}

impl DeviceSettings {
    pub(crate) fn apply(&mut self, change: DeviceSettingsChange) {
        match change {
            DeviceSettingsChange::SetTheme(theme) => self.theme = theme,
            DeviceSettingsChange::SetRowDensity(density) => self.row_density = density,
            DeviceSettingsChange::SetTextSize(size) => self.text_size = size,
            DeviceSettingsChange::SetTrackColumn { column, visible } => {
                let columns = &mut self.columns;
                match column {
                    TrackColumn::Number => columns.number = visible,
                    TrackColumn::Artist => columns.artist = visible,
                    TrackColumn::Album => columns.album = visible,
                    TrackColumn::Year => columns.year = visible,
                    TrackColumn::Listens => columns.listens = visible,
                    TrackColumn::Elo => columns.elo = visible,
                    TrackColumn::Size => columns.size = visible,
                    TrackColumn::Duration => columns.duration = visible,
                }
            }
            DeviceSettingsChange::SetRailSide(side) => self.rail_side = side,
            DeviceSettingsChange::SetSidebarWidth(width) => self.sidebar_width = width,
            DeviceSettingsChange::SetPlayerFileInfo(shown) => self.player_file_info = shown,
            DeviceSettingsChange::SetSidePanel(shown) => self.side_panel = shown,
            DeviceSettingsChange::SetSidePanelWidth(width) => self.side_panel_width = width,
            DeviceSettingsChange::SetVolumeNormalization(on) => self.volume_normalization = on,
            DeviceSettingsChange::SetDuelLocalOnly(on) => self.duel_local_only = on,
            DeviceSettingsChange::SetTelemetry(on) => self.telemetry = on,
            DeviceSettingsChange::SetAutoDownloadMargin(bytes) => {
                self.auto_download_margin_bytes = bytes
            }
            DeviceSettingsChange::SetDownloadErrorNotifications(on) => {
                self.notifications.download_errors = on
            }
            DeviceSettingsChange::SetNowPlayingNotifications(on) => {
                self.notifications.now_playing = on
            }
        }
    }

    pub(crate) fn set_track_sort(&mut self, selection: Option<TagSelection>, sort: TrackSortSpec) {
        match selection {
            Some(selection) => {
                self.tag_sorts.insert(selection, sort);
            }
            None => self.all_music_track_sort = Some(sort),
        }
    }

    /// Keep, or stop keeping, the tracks of `tag` in `library`. While the
    /// whole library is kept, every tag already is: nothing changes.
    pub(crate) fn set_auto_download_tag(&mut self, library: &LibraryId, tag: &TagId, keep: bool) {
        match (self.auto_downloads.get_mut(library), keep) {
            (Some(AutoDownload::All), _) => {}
            (Some(AutoDownload::Tags(tags)), true) => {
                tags.insert(tag.clone());
            }
            (Some(AutoDownload::Tags(tags)), false) => {
                tags.remove(tag);
                if tags.is_empty() {
                    self.auto_downloads.remove(library);
                }
            }
            (None, true) => {
                self.auto_downloads.insert(
                    library.clone(),
                    AutoDownload::Tags(BTreeSet::from([tag.clone()])),
                );
            }
            (None, false) => {}
        }
    }

    /// Keep the whole of `library`, or nothing of it: turning it on replaces
    /// the tags chosen before, so turning it off again keeps nothing.
    pub(crate) fn set_auto_download_library(&mut self, library: &LibraryId, keep: bool) {
        if keep {
            self.auto_downloads
                .insert(library.clone(), AutoDownload::All);
        } else if self.auto_downloads.get(library) == Some(&AutoDownload::All) {
            self.auto_downloads.remove(library);
        }
    }

    pub(crate) fn forget_library(&mut self, library: &LibraryId) {
        self.auto_downloads.remove(library);
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ThemeChoice {
    #[default]
    System,
    Dark,
    Light,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum RowDensity {
    #[default]
    Comfortable,
    Compact,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum TextSize {
    Small,
    #[default]
    Default,
    Large,
}

/// The side of the catalog listings' rail (ADR 0012).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RailSide {
    Left,
    Right,
}

impl Default for RailSide {
    /// On the left on desktop; on a phone on the right, under the thumb.
    fn default() -> Self {
        if cfg!(any(target_os = "ios", target_os = "android")) {
            Self::Right
        } else {
            Self::Left
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrackColumns {
    pub number: bool,
    pub artist: bool,
    pub album: bool,
    pub year: bool,
    pub listens: bool,
    pub elo: bool,
    pub size: bool,
    pub duration: bool,
}

#[derive(Clone, Copy, Debug)]
pub enum TrackColumn {
    Number,
    Artist,
    Album,
    Year,
    Listens,
    Elo,
    Size,
    Duration,
}

impl Default for TrackColumns {
    fn default() -> Self {
        Self {
            number: true,
            artist: true,
            album: true,
            year: true,
            listens: false,
            elo: false,
            size: false,
            duration: true,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotificationPreferences {
    pub download_errors: bool,
    pub now_playing: bool,
}

impl Default for NotificationPreferences {
    /// Track-change notifications are off on mobile: phones already show the
    /// playing track in the system media controls.
    fn default() -> Self {
        Self {
            download_errors: true,
            now_playing: !cfg!(any(target_os = "ios", target_os = "android")),
        }
    }
}

#[cfg(test)]
mod tests;
