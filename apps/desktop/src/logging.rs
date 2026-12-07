//! The desktop app's logger: `LEVEL target: message` on stderr. The level
//! comes from `TAPE_LOG` (`error`, `warn`, `info`, `debug`, `trace`); the
//! default is `info`. Other crates' `info` is left out below `debug`:
//! Symphonia, for one, says something for every file it opens.

use std::io::Write as _;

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
            let mut stderr = std::io::stderr().lock();
            let _ = writeln!(
                stderr,
                "{} {}: {}",
                record.level(),
                record.target(),
                record.args()
            );
        }
    }

    fn flush(&self) {}
}

/// Install the stderr logger. Call first thing in `main`.
pub fn init() {
    let level = std::env::var("TAPE_LOG")
        .ok()
        .and_then(|value| value.parse::<log::LevelFilter>().ok())
        .unwrap_or(log::LevelFilter::Info);
    let logger = Box::leak(Box::new(StderrLogger { level }));
    let _ = log::set_logger(logger);
    log::set_max_level(level);
}
