//! The desktop app's logger: `LEVEL target: message` on stderr. The level
//! comes from `TAPE_LOG` (`error`, `warn`, `info`, `debug`, `trace`); the
//! default is `info`. Other crates' `info` is left out below `debug`:
//! Symphonia, for one, says something for every file it opens.
//!
//! It also keeps its last lines in memory, for a bug report ([`recent`]).

use std::collections::VecDeque;
use std::io::Write as _;
use std::sync::Mutex;

/// How much of the log [`recent`] keeps, in bytes: what a bug report takes.
const RECENT_BYTES: usize = 32 * 1024;

static RECENT: Mutex<Recent> = Mutex::new(Recent {
    lines: VecDeque::new(),
    bytes: 0,
});

struct Recent {
    lines: VecDeque<String>,
    bytes: usize,
}

impl Recent {
    fn push(&mut self, line: String) {
        self.bytes += line.len() + 1;
        self.lines.push_back(line);
        while self.bytes > RECENT_BYTES
            && let Some(oldest) = self.lines.pop_front()
        {
            self.bytes -= oldest.len() + 1;
        }
    }
}

/// The last lines logged, oldest first, at most [`RECENT_BYTES`].
pub(crate) fn recent() -> String {
    let recent = RECENT
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut text = String::with_capacity(recent.bytes);
    for line in &recent.lines {
        text.push_str(line);
        text.push('\n');
    }
    text
}

struct StderrLogger {
    level: log::LevelFilter,
}

impl log::Log for StderrLogger {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        metadata.level() <= self.level
            && (metadata.target().starts_with("tape")
                || metadata.level() <= log::Level::Warn
                || self.level >= log::LevelFilter::Debug)
    }

    fn log(&self, record: &log::Record<'_>) {
        if self.enabled(record.metadata()) {
            let line = format!("{} {}: {}", record.level(), record.target(), record.args());
            let _ = writeln!(std::io::stderr().lock(), "{line}");
            // A line longer than the whole buffer would only push the others out.
            if line.len() < RECENT_BYTES {
                RECENT
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .push(line);
            }
        }
    }

    fn flush(&self) {}
}

/// Install the logger. Call first thing in `main`.
pub fn init() {
    let level = std::env::var("TAPE_LOG")
        .ok()
        .and_then(|value| value.parse::<log::LevelFilter>().ok())
        .unwrap_or(log::LevelFilter::Info);
    let logger = Box::leak(Box::new(StderrLogger { level }));
    let _ = log::set_logger(logger);
    log::set_max_level(level);
}
