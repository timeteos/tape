//! Calendar selection and on-demand, whole-library listening statistics.
use crate::{AppError, AppResult, TapeApp, state::app::AppState};
use chrono::{DateTime, Datelike, Duration, FixedOffset, Local, Months, NaiveDate, TimeZone};
use tape_catalog::{ListeningStats, StatsBucket, StatsEntry};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum StatsPeriod {
    Week,
    #[default]
    Month,
    Year,
    AllTime,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ListeningStatsViewModel {
    pub period: StatsPeriod,
    pub back: u32,
    pub title: String,
    pub can_go_forward: bool,
    pub totals: ListeningStats,
    pub previous_seconds: Option<i64>,
    pub previous_label: String,
    pub days_in_period: Option<i64>,
}

struct Range {
    start: NaiveDate,
    end: NaiveDate,
    previous: NaiveDate,
}

fn range(today: NaiveDate, period: StatsPeriod, back: u32) -> Option<Range> {
    let (start, end, previous) = match period {
        StatsPeriod::Week => {
            let start = today.checked_sub_signed(Duration::days(
                i64::from(today.weekday().num_days_from_monday()) + i64::from(back) * 7,
            ))?;
            (
                start,
                start.checked_add_signed(Duration::days(7))?,
                start.checked_sub_signed(Duration::days(7))?,
            )
        }
        StatsPeriod::Month | StatsPeriod::Year => {
            let months = if period == StatsPeriod::Year { 12 } else { 1 };
            let base = NaiveDate::from_ymd_opt(
                today.year(),
                if months == 12 { 1 } else { today.month() },
                1,
            )?;
            let start = base.checked_sub_months(Months::new(back.checked_mul(months)?))?;
            (
                start,
                start.checked_add_months(Months::new(months))?,
                start.checked_sub_months(Months::new(months))?,
            )
        }
        StatsPeriod::AllTime => return None,
    };
    Some(Range {
        start,
        end,
        previous,
    })
}

fn midnight(date: NaiveDate, offset: FixedOffset) -> i64 {
    offset
        .from_local_datetime(&date.and_hms_opt(0, 0, 0).unwrap())
        .single()
        .unwrap()
        .timestamp_millis()
}

pub(crate) async fn show(state: &AppState, period: StatsPeriod, back: u32) -> AppResult<()> {
    state
        .listening_stats
        .publish(read(state, period, back).await?);
    Ok(())
}

impl TapeApp {
    /// Read listening statistics without publishing a view.
    pub async fn listening_stats(
        &self,
        period: StatsPeriod,
        back: u32,
    ) -> AppResult<ListeningStatsViewModel> {
        let state = self.app_state()?;
        self.inner
            .runtime
            .spawn(async move { read(&state, period, back).await })
            .await
            .map_err(|error| AppError::Failed(error.to_string()))?
    }
}

async fn read(
    state: &AppState,
    period: StatsPeriod,
    back: u32,
) -> AppResult<ListeningStatsViewModel> {
    let now = Local::now().fixed_offset();
    let offset = *now.offset();
    let catalog = &state.library.catalog;
    let bucket = if matches!(period, StatsPeriod::Week | StatsPeriod::Month) {
        StatsBucket::Day
    } else {
        StatsBucket::Month
    };
    let back = if period == StatsPeriod::AllTime {
        0
    } else {
        back
    };
    let selected = range(now.date_naive(), period, back);
    if selected.is_none() && period != StatsPeriod::AllTime {
        return Err(AppError::Invalid(
            "Listening period is outside the calendar range".into(),
        ));
    }
    let (from, to) = selected
        .as_ref()
        .map_or((i64::MIN, now.timestamp_millis()), |r| {
            (midnight(r.start, offset), midnight(r.end, offset))
        });
    let mut totals = catalog
        .listening_stats(from, to, offset.local_minus_utc(), bucket)
        .await?;
    let first = totals
        .first_at_ms
        .and_then(DateTime::from_timestamp_millis)
        .map(|d| d.with_timezone(&offset).date_naive())
        .unwrap_or(now.date_naive());
    let title = match period {
        StatsPeriod::Week => {
            let r = selected.as_ref().unwrap();
            format!(
                "{} – {}",
                r.start.format("%b %-d, %Y"),
                (r.end - Duration::days(1)).format("%b %-d, %Y")
            )
        }
        StatsPeriod::Month => selected.as_ref().unwrap().start.format("%B %Y").to_string(),
        StatsPeriod::Year => selected.as_ref().unwrap().start.format("%Y").to_string(),
        StatsPeriod::AllTime => format!("Since {}", first.format("%B %Y")),
    };
    let previous_seconds = if let Some(r) = &selected {
        let previous_from = midnight(r.previous, offset);
        // The current period is under way: compare with as much of the
        // previous one.
        let previous_to = if back == 0 {
            (previous_from + now.timestamp_millis() - from).min(from)
        } else {
            from
        };
        Some(
            catalog
                .listening_stats(previous_from, previous_to, offset.local_minus_utc(), bucket)
                .await?
                .seconds,
        )
    } else {
        None
    };
    let previous_label = selected
        .as_ref()
        .map(|r| match period {
            StatsPeriod::Week => "last week".into(),
            StatsPeriod::Month => r.previous.format("%B").to_string(),
            _ => r.previous.format("%Y").to_string(),
        })
        .unwrap_or_default();
    let mut date = selected
        .as_ref()
        .map_or(first.with_day(1).unwrap(), |r| r.start);
    let end = selected
        .as_ref()
        .map_or(now.date_naive() + Duration::days(1), |r| r.end);
    let mut buckets = Vec::new();
    while date < end {
        let key = date
            .format(if bucket == StatsBucket::Day {
                "%Y-%m-%d"
            } else {
                "%Y-%m"
            })
            .to_string();
        let value = totals
            .buckets
            .iter()
            .find(|b| b.name == key)
            .map_or(0, |b| b.value);
        buckets.push(StatsEntry {
            name: date
                .format(if bucket == StatsBucket::Day {
                    "%a %-d %b"
                } else {
                    "%b %Y"
                })
                .to_string(),
            detail: date
                .format(match period {
                    StatsPeriod::Week => "%a",
                    StatsPeriod::Month => "%-d",
                    StatsPeriod::Year => "%b",
                    StatsPeriod::AllTime => "%b %Y",
                })
                .to_string(),
            value,
        });
        date = if bucket == StatsBucket::Day {
            date + Duration::days(1)
        } else {
            date.checked_add_months(Months::new(1)).unwrap()
        };
    }
    totals.buckets = buckets;
    Ok(ListeningStatsViewModel {
        period,
        back,
        title,
        can_go_forward: back > 0,
        totals,
        previous_seconds,
        previous_label,
        days_in_period: selected.map(|r| (r.end - r.start).num_days()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn day(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }
    #[test]
    fn calendar_ranges() {
        let r = range(day(2026, 1, 1), StatsPeriod::Week, 0).unwrap();
        assert_eq!((r.start, r.end), (day(2025, 12, 29), day(2026, 1, 5)));
        assert_eq!(
            range(day(2026, 1, 1), StatsPeriod::Week, 1).unwrap().start,
            day(2025, 12, 22)
        );
        for (year, days) in [(2024, 29), (2025, 28)] {
            let r = range(day(year, 3, 12), StatsPeriod::Month, 1).unwrap();
            assert_eq!((r.end - r.start).num_days(), days);
        }
        let r = range(day(2026, 1, 1), StatsPeriod::Year, 1).unwrap();
        assert_eq!((r.start, r.end), (day(2025, 1, 1), day(2026, 1, 1)));
    }
}
