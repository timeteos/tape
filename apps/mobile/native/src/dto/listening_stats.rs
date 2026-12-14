use serde::Serialize;
use tape_app::{ListeningStatsViewModel, StatsEntry, StatsPeriod};

use crate::{MobileBridgeError, MobileBridgeResult};

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum StatsPeriodDto {
    Week,
    Month,
    Year,
    AllTime,
}

impl StatsPeriodDto {
    pub fn parse(period: &str) -> MobileBridgeResult<Self> {
        match period {
            "week" => Ok(Self::Week),
            "month" => Ok(Self::Month),
            "year" => Ok(Self::Year),
            "allTime" => Ok(Self::AllTime),
            _ => Err(MobileBridgeError::new(format!(
                "unknown listening statistics period: {period}"
            ))),
        }
    }
}

impl From<StatsPeriodDto> for StatsPeriod {
    fn from(value: StatsPeriodDto) -> Self {
        match value {
            StatsPeriodDto::Week => Self::Week,
            StatsPeriodDto::Month => Self::Month,
            StatsPeriodDto::Year => Self::Year,
            StatsPeriodDto::AllTime => Self::AllTime,
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ListeningStatsDto {
    pub period: StatsPeriodDto,
    pub back: u32,
    pub title: String,
    pub can_go_forward: bool,
    pub previous_seconds: Option<i64>,
    pub previous_label: String,
    pub days_in_period: Option<i64>,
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
    pub hours: Vec<i64>,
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
            period: match view.period {
                StatsPeriod::Week => StatsPeriodDto::Week,
                StatsPeriod::Month => StatsPeriodDto::Month,
                StatsPeriod::Year => StatsPeriodDto::Year,
                StatsPeriod::AllTime => StatsPeriodDto::AllTime,
            },
            back: view.back,
            title: view.title,
            can_go_forward: view.can_go_forward,
            previous_seconds: view.previous_seconds,
            previous_label: view.previous_label,
            days_in_period: view.days_in_period,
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
                hours: stats.hours,
                devices: stats.devices.into_iter().map(Into::into).collect(),
            },
        }
    }
}
