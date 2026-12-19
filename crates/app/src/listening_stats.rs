//! On-demand, whole-library listening statistics over the last days (or
//! since the first listen), and their listens as CSV.
use crate::{AppResult, TapeApp, state::app::AppState};
use chrono::{DateTime, Datelike, Duration, FixedOffset, Local, Months, NaiveDate, TimeZone};
use tape_catalog::{ListeningStats, StatsBucket, StatsEntry};

/// How far back the statistics look, today included.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum StatsRange {
    /// The last 7 days.
    Week,
    /// The last 30 days.
    #[default]
    Month,
    /// The last 365 days.
    Year,
    /// Since the first listen.
    Ever,
}

impl StatsRange {
    /// Its length in days; `None` for `Ever`.
    pub fn days(self) -> Option<i64> {
        match self {
            Self::Week => Some(7),
            Self::Month => Some(30),
            Self::Year => Some(365),
            Self::Ever => None,
        }
    }

    /// The ranges worth offering when the first listen was `age` days ago
    /// (0: today, or none yet): 7 and 30 days always, a year once listens go
    /// back further than 30 days, ever once they go back further than a
    /// year (before, each would show the same as the shorter one).
    pub fn offered(age: i64) -> Vec<Self> {
        let mut ranges = vec![Self::Week, Self::Month];
        if age >= 30 {
            ranges.push(Self::Year);
        }
        if age >= 365 {
            ranges.push(Self::Ever);
        }
        ranges
    }
}

/// What a bucket of the chart is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum StatsBucketing {
    #[default]
    Day,
    /// Seven days, counted back from today; the oldest one takes the days
    /// left over.
    Week,
    Month,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListeningStatsViewModel {
    pub range: StatsRange,
    /// What to offer to choose from ([`StatsRange::offered`]); `range` is
    /// one of them.
    pub ranges: Vec<StatsRange>,
    /// Its first and last day, as words.
    pub title: String,
    /// `buckets` holds every bucket of the range, empty ones too, oldest
    /// first: `name` says it in full, `detail` short, for an axis.
    pub totals: ListeningStats,
    pub bucketing: StatsBucketing,
    /// The listening time of as many days just before; none for `Ever`.
    pub previous_seconds: Option<i64>,
    /// What `previous_seconds` covers: "the 7 days before".
    pub previous_label: String,
    pub days_in_range: i64,
}

impl Default for ListeningStatsViewModel {
    /// Before the first read: no listens, the ranges always offered.
    fn default() -> Self {
        Self {
            range: StatsRange::default(),
            ranges: StatsRange::offered(0),
            title: String::new(),
            totals: ListeningStats::default(),
            bucketing: StatsBucketing::default(),
            previous_seconds: None,
            previous_label: String::new(),
            days_in_range: 0,
        }
    }
}

fn midnight(date: NaiveDate, offset: FixedOffset) -> i64 {
    offset
        .from_local_datetime(&date.and_hms_opt(0, 0, 0).unwrap())
        .single()
        .unwrap()
        .timestamp_millis()
}

fn local_date(at_ms: i64, offset: FixedOffset) -> Option<NaiveDate> {
    DateTime::from_timestamp_millis(at_ms).map(|d| d.with_timezone(&offset).date_naive())
}

/// The first day of `range` ending `today`, `first` being the first
/// listen's day.
fn first_day(range: StatsRange, today: NaiveDate, first: NaiveDate) -> NaiveDate {
    match range.days() {
        Some(days) => today - Duration::days(days - 1),
        None => first.min(today),
    }
}

/// The buckets of `[start, today]` with the time of `days` (by
/// `YYYY-MM-DD` or, for months, `YYYY-MM`), empty ones included.
fn buckets(
    bucketing: StatsBucketing,
    start: NaiveDate,
    today: NaiveDate,
    days: &[StatsEntry],
) -> Vec<StatsEntry> {
    let seconds = |key: String| days.iter().find(|b| b.name == key).map_or(0, |b| b.value);
    let day_seconds = |date: NaiveDate| seconds(date.format("%Y-%m-%d").to_string());
    let mut buckets = Vec::new();
    match bucketing {
        StatsBucketing::Day => {
            let mut date = start;
            while date <= today {
                buckets.push(StatsEntry {
                    name: date.format("%a %-d %b %Y").to_string(),
                    detail: date.format("%b %-d").to_string(),
                    value: day_seconds(date),
                });
                date += Duration::days(1);
            }
        }
        StatsBucketing::Week => {
            let mut end = today;
            while end >= start {
                let from = if end - Duration::days(13) < start {
                    start
                } else {
                    end - Duration::days(6)
                };
                let mut value = 0;
                let mut date = from;
                while date <= end {
                    value += day_seconds(date);
                    date += Duration::days(1);
                }
                buckets.push(StatsEntry {
                    name: format!("{} – {}", from.format("%b %-d"), end.format("%b %-d, %Y")),
                    detail: from.format("%b %-d").to_string(),
                    value,
                });
                end = from - Duration::days(1);
            }
            buckets.reverse();
        }
        StatsBucketing::Month => {
            let mut date = start.with_day0(0).unwrap_or(start);
            while date <= today {
                buckets.push(StatsEntry {
                    name: date.format("%B %Y").to_string(),
                    detail: date.format("%b %Y").to_string(),
                    value: seconds(date.format("%Y-%m").to_string()),
                });
                date = date.checked_add_months(Months::new(1)).unwrap();
            }
        }
    }
    buckets
}

pub(crate) async fn show(state: &AppState, range: StatsRange) -> AppResult<()> {
    state.listening_stats.publish(read(state, range).await?);
    Ok(())
}

impl TapeApp {
    /// Read listening statistics without publishing a view.
    pub async fn listening_stats(&self, range: StatsRange) -> AppResult<ListeningStatsViewModel> {
        let state = self.app_state()?;
        self.on_app_runtime(async move { read(&state, range).await })
            .await
    }

    /// The listens of `range` as CSV, oldest first: when each ended (RFC
    /// 3339, local time), the track, its artists and album, the device, the
    /// seconds heard and the track duration in seconds.
    pub async fn listens_csv(&self, range: StatsRange) -> AppResult<String> {
        let state = self.app_state()?;
        self.on_app_runtime(async move {
            let now = Local::now().fixed_offset();
            let offset = *now.offset();
            let catalog = &state.library.catalog;
            let today = now.date_naive();
            let from = match range.days() {
                Some(_) => midnight(first_day(range, today, today), offset),
                None => i64::MIN,
            };
            let to = midnight(today + Duration::days(1), offset);
            let listens = catalog.listens(from, to).await?;
            let mut csv = String::from(
                "ended_at,track,artists,album,device,seconds_heard,track_duration_seconds\n",
            );
            for listen in listens {
                let ended = DateTime::from_timestamp_millis(listen.at_ms)
                    .map(|d| d.with_timezone(&offset).to_rfc3339())
                    .unwrap_or_default();
                let fields = [
                    ended,
                    listen.title,
                    listen.artists,
                    listen.album.unwrap_or_default(),
                    listen.device,
                    listen.seconds.to_string(),
                    listen.duration_seconds.to_string(),
                ];
                let row: Vec<String> = fields.iter().map(|f| csv_field(f)).collect();
                csv.push_str(&row.join(","));
                csv.push('\n');
            }
            Ok(csv)
        })
        .await
    }
}

/// A CSV field (RFC 4180): quoted, quotes doubled, when it holds a comma,
/// a quote or a line break.
fn csv_field(field: &str) -> String {
    if field.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", field.replace('"', "\"\""))
    } else {
        field.to_owned()
    }
}

async fn read(state: &AppState, range: StatsRange) -> AppResult<ListeningStatsViewModel> {
    let now = Local::now().fixed_offset();
    let offset = *now.offset();
    let catalog = &state.library.catalog;
    let today = now.date_naive();
    let utc_offset = offset.local_minus_utc();
    let to = midnight(today + Duration::days(1), offset);
    // The first listen decides where `Ever` starts and what is offered.
    let first = catalog
        .first_listen_at_ms()
        .await?
        .and_then(|at| local_date(at, offset))
        .unwrap_or(today);
    let ranges = StatsRange::offered((today - first).num_days());
    // A range no longer offered shows as the longest one offered.
    let range = if ranges.contains(&range) {
        range
    } else {
        ranges[ranges.len() - 1]
    };
    let start = first_day(range, today, first);
    let from = midnight(start, offset);
    let bucketing = match range {
        StatsRange::Week | StatsRange::Month => StatsBucketing::Day,
        StatsRange::Year => StatsBucketing::Week,
        StatsRange::Ever => StatsBucketing::Month,
    };
    let bucket = if bucketing == StatsBucketing::Month {
        StatsBucket::Month
    } else {
        StatsBucket::Day
    };
    let mut totals = catalog
        .listening_stats(from, to, utc_offset, bucket)
        .await?;
    totals.buckets = buckets(bucketing, start, today, &totals.buckets);
    let previous_seconds = match range.days() {
        Some(days) => Some(
            catalog
                .listening_stats(
                    midnight(start - Duration::days(days), offset),
                    from,
                    utc_offset,
                    StatsBucket::Day,
                )
                .await?
                .seconds,
        ),
        None => None,
    };
    let previous_label = match range {
        StatsRange::Week => "the 7 days before",
        StatsRange::Month => "the 30 days before",
        StatsRange::Year => "the year before",
        StatsRange::Ever => "",
    }
    .to_owned();
    let title = if range == StatsRange::Ever {
        format!("Since {}", start.format("%B %-d, %Y"))
    } else {
        format!(
            "{} – {}",
            start.format("%b %-d, %Y"),
            today.format("%b %-d, %Y")
        )
    };
    Ok(ListeningStatsViewModel {
        range,
        ranges,
        title,
        totals,
        bucketing,
        previous_seconds,
        previous_label,
        days_in_range: (today - start).num_days() + 1,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }

    #[test]
    fn longer_ranges_are_offered_once_listens_go_back_further() {
        use StatsRange::*;
        assert_eq!(StatsRange::offered(0), vec![Week, Month]);
        assert_eq!(StatsRange::offered(29), vec![Week, Month]);
        assert_eq!(StatsRange::offered(30), vec![Week, Month, Year]);
        assert_eq!(StatsRange::offered(364), vec![Week, Month, Year]);
        assert_eq!(StatsRange::offered(365), vec![Week, Month, Year, Ever]);
    }

    #[test]
    fn ranges_end_today_and_ever_starts_at_the_first_listen() {
        let today = day(2026, 3, 1);
        assert_eq!(first_day(StatsRange::Week, today, today), day(2026, 2, 23));
        assert_eq!(first_day(StatsRange::Year, today, today), day(2025, 3, 2));
        assert_eq!(
            first_day(StatsRange::Ever, today, day(2024, 5, 9)),
            day(2024, 5, 9)
        );
    }

    #[test]
    fn buckets_cover_the_range_with_empty_ones() {
        let entry = |name: &str, value| StatsEntry {
            name: name.into(),
            detail: String::new(),
            value,
        };
        let days = [entry("2026-02-24", 60), entry("2026-03-01", 30)];
        let daily = buckets(
            StatsBucketing::Day,
            day(2026, 2, 23),
            day(2026, 3, 1),
            &days,
        );
        assert_eq!(
            daily.iter().map(|b| b.value).collect::<Vec<_>>(),
            vec![0, 60, 0, 0, 0, 0, 30]
        );
        assert_eq!(daily[0].detail, "Feb 23");

        // 16 days: the oldest week takes the two days left over.
        let weekly = buckets(
            StatsBucketing::Week,
            day(2026, 2, 14),
            day(2026, 3, 1),
            &days,
        );
        assert_eq!(
            weekly
                .iter()
                .map(|b| (b.detail.as_str(), b.value))
                .collect::<Vec<_>>(),
            vec![("Feb 14", 0), ("Feb 23", 90)]
        );

        let months = [entry("2026-01", 10), entry("2026-03", 5)];
        let monthly = buckets(
            StatsBucketing::Month,
            day(2026, 1, 20),
            day(2026, 3, 1),
            &months,
        );
        assert_eq!(
            monthly
                .iter()
                .map(|b| (b.detail.as_str(), b.value))
                .collect::<Vec<_>>(),
            vec![("Jan 2026", 10), ("Feb 2026", 0), ("Mar 2026", 5)]
        );
    }

    #[test]
    fn csv_fields_are_quoted_when_needed() {
        assert_eq!(csv_field("Naima"), "Naima");
        assert_eq!(csv_field("Coltrane, John"), "\"Coltrane, John\"");
        assert_eq!(csv_field("12\" mix"), "\"12\"\" mix\"");
    }
}
