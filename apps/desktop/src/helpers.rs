use chrono::{DateTime, Local};
use gpui::{Action, App, KeyBinding, KeyBindingContextPredicate};

/// A key binding whose keystrokes may use `secondary`: cmd on macOS, ctrl
/// elsewhere. `KeyBinding::new` rejects it, as it depends on the host.
pub(crate) fn secondary_binding<A: Action>(
    keystrokes: &str,
    action: A,
    context: Option<&str>,
    cx: &App,
) -> KeyBinding {
    let context = context.map(|context| {
        KeyBindingContextPredicate::parse(context)
            .expect("valid key context")
            .into()
    });
    KeyBinding::load(keystrokes, Box::new(action), context, false, None, cx)
        .expect("valid keystrokes")
}

/// "A", "A and B", "A, B and C".
pub(crate) fn list_and<'a>(items: impl Iterator<Item = &'a str>) -> String {
    let items: Vec<_> = items.collect();
    match items.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
        Some((last, _)) => (*last).to_owned(),
        None => String::new(),
    }
}

/// "1 track", "3 tracks".
pub(crate) fn tracks_text(count: usize) -> String {
    if count == 1 {
        "1 track".to_owned()
    } else {
        format!("{count} tracks")
    }
}

/// How long ago `at_ms` (milliseconds since the epoch) was, compactly: "now",
/// "12 min ago", "3 h ago", "2 d ago", "3 w ago", then the date.
pub(crate) fn time_ago(at_ms: i64, now: DateTime<Local>) -> String {
    let Some(at) = DateTime::from_timestamp_millis(at_ms) else {
        return String::new();
    };
    let elapsed = now.signed_duration_since(at);
    match elapsed.num_minutes() {
        ..=0 => "now".to_owned(),
        minutes @ 1..=59 => format!("{minutes} min ago"),
        _ if elapsed.num_hours() < 24 => format!("{} h ago", elapsed.num_hours()),
        _ if elapsed.num_days() < 7 => format!("{} d ago", elapsed.num_days()),
        _ if elapsed.num_days() < 28 => format!("{} w ago", elapsed.num_days() / 7),
        _ => at.with_timezone(&Local).format("%Y-%m-%d").to_string(),
    }
}

/// "Artist · 1989": the text with an album's year after it, if it has one.
pub(crate) fn with_year(text: impl Into<String>, year: Option<u32>) -> String {
    let text = text.into();
    match year {
        Some(year) => format!("{text} · {year}"),
        None => text,
    }
}

pub(crate) fn format_millis(value_ms: u64) -> String {
    format_seconds(value_ms / 1_000)
}

pub(crate) fn format_seconds(value_seconds: u64) -> String {
    let (minutes, seconds) = duration_parts(value_seconds);
    format!("{minutes:02}:{seconds:02}")
}

pub(crate) fn duration_parts(seconds: u64) -> (u64, u64) {
    (seconds / 60, seconds % 60)
}

/// A long length, to the minute: "42 min", "3 h 12 min", "81 h".
pub(crate) fn format_total_duration(value_seconds: u64) -> String {
    let minutes = (value_seconds + 30) / 60;
    let (hours, minutes) = (minutes / 60, minutes % 60);
    match (hours, minutes) {
        (0, minutes) => format!("{minutes} min"),
        (hours, 0) => format!("{hours} h"),
        (hours, _) if hours >= 100 => format!("{hours} h"),
        (hours, minutes) => format!("{hours} h {minutes} min"),
    }
}

const BYTE_UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];

/// `bytes` in `BYTE_UNITS[unit]`, rounded as shown: to one decimal under
/// 100, to a whole number above it and for bytes.
fn rounded(bytes: u64, unit: usize) -> f64 {
    let value = bytes as f64 / 1000_f64.powi(unit as i32);
    if unit == 0 || value >= 99.95 {
        value.round()
    } else {
        (value * 10.0).round() / 10.0
    }
}

/// `bytes` in `BYTE_UNITS[unit]`, without the unit: "820", "1.2".
fn amount(bytes: u64, unit: usize) -> String {
    let value = rounded(bytes, unit);
    if unit == 0 || value >= 100.0 {
        format!("{value:.0}")
    } else {
        format!("{value:.1}")
    }
}

/// The unit `bytes` reads best in, chosen after rounding so that 999.95 MB
/// reads "1.0 GB", not "1000 MB".
fn unit_of(bytes: u64) -> usize {
    let mut unit = 0;
    while unit < BYTE_UNITS.len() - 1 && rounded(bytes, unit) >= 1000.0 {
        unit += 1;
    }
    unit
}

/// A file size in decimal units, like the macOS Finder: "820 KB", "1.2 GB".
pub(crate) fn format_bytes(bytes: u64) -> String {
    let unit = unit_of(bytes);
    format!("{} {}", amount(bytes, unit), BYTE_UNITS[unit])
}

/// A part of a whole, in the whole's unit: "494/657 MB".
pub(crate) fn format_bytes_of(part: u64, whole: u64) -> String {
    let unit = unit_of(whole);
    format!(
        "{}/{} {}",
        amount(part, unit),
        amount(whole, unit),
        BYTE_UNITS[unit]
    )
}

/// A transfer rate in decimal units: "820 KB/s", "12.4 MB/s".
pub(crate) fn format_speed(bytes_per_second: u64) -> String {
    format!("{}/s", format_bytes(bytes_per_second))
}

/// What the player shows of an audio file: `FLAC · 44.1 kHz · 1 024 kb/s`,
/// each part left out when unknown.
pub(crate) fn format_audio_info(audio: &tape_core::import::AudioProperties) -> String {
    let sample_rate = audio.sample_rate_hz.map(|hz| {
        let tenths = (hz + 50) / 100;
        match tenths % 10 {
            0 => format!("{} kHz", tenths / 10),
            fraction => format!("{}.{fraction} kHz", tenths / 10),
        }
    });
    let bitrate = audio.bitrate_kbps.map(|kbps| match kbps {
        1000.. => format!("{} {:03} kb/s", kbps / 1000, kbps % 1000),
        _ => format!("{kbps} kb/s"),
    });
    [Some(audio.file_type.clone()), sample_rate, bitrate]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audio_info_leaves_out_what_is_unknown() {
        let audio = |sample_rate_hz, bitrate_kbps| tape_core::import::AudioProperties {
            file_type: "FLAC".to_owned(),
            bitrate_kbps,
            sample_rate_hz,
        };
        assert_eq!(
            format_audio_info(&audio(Some(44_100), Some(1024))),
            "FLAC · 44.1 kHz · 1 024 kb/s"
        );
        assert_eq!(
            format_audio_info(&audio(Some(48_000), Some(320))),
            "FLAC · 48 kHz · 320 kb/s"
        );
        assert_eq!(
            format_audio_info(&audio(Some(96_000), None)),
            "FLAC · 96 kHz"
        );
        assert_eq!(format_audio_info(&audio(None, None)), "FLAC");
    }

    #[test]
    fn total_durations_read_to_the_minute() {
        assert_eq!(format_total_duration(0), "0 min");
        assert_eq!(format_total_duration(42 * 60 + 10), "42 min");
        assert_eq!(format_total_duration(3 * 3600), "3 h");
        assert_eq!(format_total_duration(3 * 3600 + 12 * 60), "3 h 12 min");
        assert_eq!(format_total_duration(81 * 3600 + 5 * 60), "81 h 5 min");
        assert_eq!(format_total_duration(120 * 3600 + 5 * 60), "120 h");
    }

    #[test]
    fn a_time_ago_is_compact() {
        let now = Local::now();
        let ago = |seconds: i64| time_ago(now.timestamp_millis() - seconds * 1_000, now);
        assert_eq!(ago(30), "now");
        assert_eq!(ago(12 * 60), "12 min ago");
        assert_eq!(ago(3 * 3_600), "3 h ago");
        assert_eq!(ago(2 * 86_400), "2 d ago");
        assert_eq!(ago(22 * 86_400), "3 w ago");
        assert_eq!(ago(60 * 86_400).len(), "2026-01-01".len());
    }

    #[test]
    fn the_year_follows_the_text_when_known() {
        assert_eq!(with_year("Artist", Some(1989)), "Artist · 1989");
        assert_eq!(with_year("Artist", None), "Artist");
    }

    #[test]
    fn sizes_use_decimal_units() {
        assert_eq!(format_bytes(0), "0 B");
        assert_eq!(format_bytes(999), "999 B");
        assert_eq!(format_bytes(820_000), "820 KB");
        assert_eq!(format_bytes(1_234_000_000), "1.2 GB");
        assert_eq!(format_bytes(45_600_000), "45.6 MB");
        assert_eq!(format_bytes(99_960_000), "100 MB");
        assert_eq!(format_bytes(999_950_000), "1.0 GB");
        assert_eq!(format_bytes(999_499), "999 KB");
        assert_eq!(format_bytes_of(494_000_000, 657_000_000), "494/657 MB");
        assert_eq!(format_bytes_of(0, 1_234_000_000), "0.0/1.2 GB");
        assert_eq!(format_bytes_of(1_234_000_000, 1_234_000_000), "1.2/1.2 GB");
        assert_eq!(format_speed(820_000), "820 KB/s");
        assert_eq!(format_speed(12_400_000), "12.4 MB/s");
    }
}
