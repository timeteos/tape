//! Local preferences shared by onboarding and every library on one device.

use std::collections::{BTreeMap, BTreeSet, btree_map::Entry};

use serde::{Deserialize, Deserializer, Serialize, de::DeserializeOwned};
use tape_core::{LibraryId, SortOrder, TagId, TrackSort};

use crate::{AlbumSortSpec, TrackSortSpec};

const SETTINGS_VERSION: u32 = 6;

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
    pub notifications: NotificationPreferences,
    /// Auto-downloads stop before free space falls under this (5 GB by default).
    pub auto_download_margin_bytes: u64,
    pub listings: BTreeMap<TagSelection, ListingView>,
    pub auto_download_tags: BTreeMap<LibraryId, BTreeSet<TagId>>,
    pub auto_download_libraries: BTreeSet<LibraryId>,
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
            side_panel: false,
            side_panel_width: 420,
            notifications: NotificationPreferences::default(),
            auto_download_margin_bytes: 5_000_000_000,
            listings: BTreeMap::new(),
            auto_download_tags: BTreeMap::new(),
            auto_download_libraries: BTreeSet::new(),
        }
    }
}

impl DeviceSettings {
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
                    Ok(Self::default())
                }
            },
        );
        result.unwrap_or_else(|error| {
            log::warn!("cannot decode device settings: {error}");
            Self::default()
        })
    }

    pub(crate) fn encode(&self) -> serde_json::Result<String> {
        serde_json::to_string(&SettingsEnvelope {
            version: SETTINGS_VERSION,
            settings: self,
        })
    }
}

/// The key for a sorted tag selection. All music uses the empty string, and
/// tracks without tags use `:`.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct TagSelection(String);

impl TagSelection {
    pub fn from_sorted_tags(tags: Option<&[TagId]>) -> Self {
        Self(match tags {
            None => String::new(),
            Some(tags) => {
                let ids: Vec<_> = tags.iter().map(|tag| tag.0.as_str()).collect();
                format!(":{}", ids.join(","))
            }
        })
    }
}

/// What this device remembers of a tag selection's listing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListingView {
    #[serde(deserialize_with = "Deserialize::deserialize")]
    pub kind: Option<ListingKind>,
    #[serde(deserialize_with = "deserialize_track_sort")]
    pub track_sort: Option<TrackSortSpec>,
    #[serde(deserialize_with = "deserialize_sort")]
    pub album_sort: Option<AlbumSortSpec>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ListingKind {
    Tracks,
    #[default]
    Albums,
    Artists,
}

fn deserialize_sort<'de, D, K>(deserializer: D) -> Result<Option<[SortOrder<K>; 3]>, D::Error>
where
    D: Deserializer<'de>,
    K: DeserializeOwned + PartialEq,
{
    let value = serde_json::Value::deserialize(deserializer)?;
    let sort: [SortOrder<K>; 3] = match serde_json::from_value(value) {
        Ok(sort) => sort,
        Err(_) => return Ok(None),
    };
    let [first, second, third] = &sort;
    Ok(
        (first.sort != second.sort && first.sort != third.sort && second.sort != third.sort)
            .then_some(sort),
    )
}

fn deserialize_track_sort<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<TrackSortSpec>, D::Error> {
    Ok(deserialize_sort(deserializer)?.filter(|sort| {
        sort.iter()
            .all(|by| by.sort != TrackSort::TagOrder || by.ascending)
    }))
}

/// An edit applied to the latest device settings.
#[derive(Debug)]
pub enum DeviceSettingsChange {
    SetTheme(ThemeChoice),
    SetRowDensity(RowDensity),
    SetTextSize(TextSize),
    SetTrackColumn {
        column: TrackColumn,
        visible: bool,
    },
    SetRailSide(RailSide),
    SetSidebarWidth(u16),
    SetPlayerFileInfo(bool),
    SetSidePanel(bool),
    SetSidePanelWidth(u16),
    SetAutoDownloadMargin(u64),
    Notifications {
        download_errors: Option<bool>,
        now_playing: Option<bool>,
    },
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
                    TrackColumn::Duration => columns.duration = visible,
                }
            }
            DeviceSettingsChange::SetRailSide(side) => self.rail_side = side,
            DeviceSettingsChange::SetSidebarWidth(width) => self.sidebar_width = width,
            DeviceSettingsChange::SetPlayerFileInfo(shown) => self.player_file_info = shown,
            DeviceSettingsChange::SetSidePanel(shown) => self.side_panel = shown,
            DeviceSettingsChange::SetSidePanelWidth(width) => self.side_panel_width = width,
            DeviceSettingsChange::SetAutoDownloadMargin(bytes) => {
                self.auto_download_margin_bytes = bytes
            }
            DeviceSettingsChange::Notifications {
                download_errors,
                now_playing,
            } => {
                let notifications = &mut self.notifications;
                notifications.download_errors =
                    download_errors.unwrap_or(notifications.download_errors);
                notifications.now_playing = now_playing.unwrap_or(notifications.now_playing);
            }
        }
    }

    pub(crate) fn set_listing_kind(&mut self, selection: TagSelection, kind: ListingKind) {
        self.listings.entry(selection).or_default().kind = Some(kind);
    }

    pub(crate) fn set_track_sort(&mut self, selection: TagSelection, sort: TrackSortSpec) {
        self.listings.entry(selection).or_default().track_sort = Some(sort);
    }

    pub(crate) fn set_album_sort(&mut self, selection: TagSelection, sort: AlbumSortSpec) {
        self.listings.entry(selection).or_default().album_sort = Some(sort);
    }

    pub(crate) fn set_auto_download_tag(&mut self, library: &LibraryId, tag: &TagId, keep: bool) {
        if keep {
            self.auto_download_tags
                .entry(library.clone())
                .or_default()
                .insert(tag.clone());
        } else if let Entry::Occupied(mut entry) = self.auto_download_tags.entry(library.clone()) {
            entry.get_mut().remove(tag);
            if entry.get().is_empty() {
                entry.remove();
            }
        }
    }

    pub(crate) fn set_auto_download_library(&mut self, library: &LibraryId, keep: bool) {
        if keep {
            self.auto_download_libraries.insert(library.clone());
        } else {
            self.auto_download_libraries.remove(library);
        }
    }

    pub(crate) fn forget_library(&mut self, library: &LibraryId) {
        self.auto_download_tags.remove(library);
        self.auto_download_libraries.remove(library);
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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum RailSide {
    #[default]
    Left,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrackColumns {
    pub number: bool,
    pub artist: bool,
    pub album: bool,
    pub year: bool,
    pub duration: bool,
}

#[derive(Clone, Copy, Debug)]
pub enum TrackColumn {
    Number,
    Artist,
    Album,
    Year,
    Duration,
}

impl Default for TrackColumns {
    fn default() -> Self {
        Self {
            number: true,
            artist: true,
            album: true,
            year: true,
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
    fn default() -> Self {
        Self {
            download_errors: true,
            now_playing: false,
        }
    }
}

#[cfg(test)]
mod tests;
