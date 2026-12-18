use serde::Serialize;
use tape_app::{ListeningStatsViewModel, StatsBucketing, StatsEntry, StatsRange};

use crate::{MobileBridgeError, MobileBridgeResult};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum StatsRangeDto {
    Week,
    Month,
    Year,
    Ever,
}

impl StatsRangeDto {
    pub fn parse(range: &str) -> MobileBridgeResult<Self> {
        match range {
            "week" => Ok(Self::Week),
            "month" => Ok(Self::Month),
            "year" => Ok(Self::Year),
            "ever" => Ok(Self::Ever),
            _ => Err(MobileBridgeError::new(format!(
                "unknown listening statistics range: {range}"
            ))),
        }
    }
}

impl From<StatsRangeDto> for StatsRange {
    fn from(value: StatsRangeDto) -> Self {
        match value {
            StatsRangeDto::Week => Self::Week,
            StatsRangeDto::Month => Self::Month,
            StatsRangeDto::Year => Self::Year,
            StatsRangeDto::Ever => Self::Ever,
        }
    }
}

impl From<StatsRange> for StatsRangeDto {
    fn from(value: StatsRange) -> Self {
        match value {
            StatsRange::Week => Self::Week,
            StatsRange::Month => Self::Month,
            StatsRange::Year => Self::Year,
            StatsRange::Ever => Self::Ever,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum StatsBucketingDto {
    Day,
    Week,
    Month,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ListeningStatsDto {
    pub range: StatsRangeDto,
    pub ranges: Vec<StatsRangeDto>,
    pub title: String,
    pub bucketing: StatsBucketingDto,
    pub previous_seconds: Option<i64>,
    pub previous_label: String,
    pub days_in_range: i64,
    pub totals: ListeningStatsTotalsDto,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ListeningStatsTotalsDto {
    pub seconds: i64,
    pub listens: i64,
    pub tracks: i64,
    pub days: i64,
    pub library_tracks: i64,
    pub buckets: Vec<StatsEntryDto>,
    pub artists: Vec<StatsEntryDto>,
    pub albums: Vec<StatsEntryDto>,
    pub top_tracks: Vec<StatsEntryDto>,
    pub top_tracks_by_time: Vec<StatsEntryDto>,
    pub devices: Vec<StatsEntryDto>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StatsEntryDto {
    pub name: String,
    pub detail: String,
    pub value: i64,
}

impl From<StatsEntry> for StatsEntryDto {
    fn from(entry: StatsEntry) -> Self {
        Self {
            name: entry.name,
            detail: entry.detail,
            value: entry.value,
        }
    }
}

impl From<ListeningStatsViewModel> for ListeningStatsDto {
    fn from(view: ListeningStatsViewModel) -> Self {
        let stats = view.totals;
        Self {
            range: view.range.into(),
            ranges: view.ranges.into_iter().map(Into::into).collect(),
            title: view.title,
            bucketing: match view.bucketing {
                StatsBucketing::Day => StatsBucketingDto::Day,
                StatsBucketing::Week => StatsBucketingDto::Week,
                StatsBucketing::Month => StatsBucketingDto::Month,
            },
            previous_seconds: view.previous_seconds,
            previous_label: view.previous_label,
            days_in_range: view.days_in_range,
            totals: ListeningStatsTotalsDto {
                seconds: stats.seconds,
                listens: stats.listens,
                tracks: stats.tracks,
                days: stats.days,
                library_tracks: stats.library_tracks,
                buckets: stats.buckets.into_iter().map(Into::into).collect(),
                artists: stats.artists.into_iter().map(Into::into).collect(),
                albums: stats.albums.into_iter().map(Into::into).collect(),
                top_tracks: stats.top_tracks.into_iter().map(Into::into).collect(),
                top_tracks_by_time: stats
                    .top_tracks_by_time
                    .into_iter()
                    .map(Into::into)
                    .collect(),
                devices: stats.devices.into_iter().map(Into::into).collect(),
            },
        }
    }
}
