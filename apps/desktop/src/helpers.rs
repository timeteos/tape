/// "1 track", "3 tracks".
pub(crate) fn tracks_text(count: usize) -> String {
    if count == 1 {
        "1 track".to_owned()
    } else {
        format!("{count} tracks")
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
    let minutes = value_seconds / 60;
    let seconds = value_seconds % 60;
    format!("{minutes:02}:{seconds:02}")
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

/// A file size in decimal units, like the macOS Finder: "820 KB", "1.2 GB".
pub(crate) fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    // One decimal under 100 (but none for bytes), rounded before choosing
    // the unit so that 999.95 MB reads "1.0 GB", not "1000 MB".
    let shown = |value: f64, unit: usize| {
        if unit == 0 || value >= 99.95 {
            value.round()
        } else {
            (value * 10.0).round() / 10.0
        }
    };
    let mut value = bytes as f64;
    let mut unit = 0;
    while unit < UNITS.len() - 1 && shown(value, unit) >= 1000.0 {
        value /= 1000.0;
        unit += 1;
    }
    let value = shown(value, unit);
    if unit == 0 || value >= 100.0 {
        format!("{value:.0} {}", UNITS[unit])
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
    }
}
