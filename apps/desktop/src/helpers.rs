pub(crate) fn format_millis(value_ms: u64) -> String {
    format_seconds(value_ms / 1_000)
}

pub(crate) fn format_seconds(value_seconds: u64) -> String {
    let minutes = value_seconds / 60;
    let seconds = value_seconds % 60;
    format!("{minutes:02}:{seconds:02}")
}
