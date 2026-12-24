//! The mobile app's logger: logcat (tag `tape`) on Android, stderr
//! elsewhere. Installed once when the bridge starts; the default level is
//! `info` in release builds, `debug` with `debug_assertions`.

use std::collections::VecDeque;
use std::sync::{Mutex, Once};

// Only this process, never written to disk. Leave room for the description
// and JSON escaping within the report endpoint's 64 KiB limit.
static RECENT: Mutex<VecDeque<u8>> = Mutex::new(VecDeque::new());
const LIMIT: usize = 32 * 1024;

fn append(log: &mut VecDeque<u8>, line: &str) {
    if line.len() > LIMIT {
        return;
    }
    while log.len() + line.len() > LIMIT {
        let end = log
            .iter()
            .position(|&b| b == b'\n')
            .unwrap_or(log.len() - 1);
        log.drain(..=end);
    }
    log.extend(line.bytes());
}

pub fn recent() -> String {
    let mut log = RECENT.lock().unwrap_or_else(|e| e.into_inner());
    String::from_utf8_lossy(log.make_contiguous()).into_owned()
}

static LOGGER: MobileLogger = MobileLogger;
static INIT: Once = Once::new();

struct MobileLogger;

impl log::Log for MobileLogger {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        metadata.level() <= log::max_level()
    }

    fn log(&self, record: &log::Record<'_>) {
        if !self.enabled(record.metadata()) {
            return;
        }
        if record.level() <= log::Level::Info && record.target().starts_with("tape") {
            let line = format!(
                "{} {}: {}\n",
                record.level(),
                record.target(),
                record.args()
            );
            append(&mut RECENT.lock().unwrap_or_else(|e| e.into_inner()), &line);
        }
        #[cfg(target_os = "android")]
        android_log(
            record.level(),
            &format!("{}: {}", record.target(), record.args()),
        );
        #[cfg(not(target_os = "android"))]
        {
            use std::io::Write as _;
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

/// Install the logger once; later calls do nothing.
pub fn init() {
    INIT.call_once(|| {
        if log::set_logger(&LOGGER).is_ok() {
            log::set_max_level(default_level());
        }
    });
}

fn default_level() -> log::LevelFilter {
    if cfg!(debug_assertions) {
        log::LevelFilter::Debug
    } else {
        log::LevelFilter::Info
    }
}

/// Logcat priorities: 2 verbose, 3 debug, 4 info, 5 warn, 6 error.
#[cfg(target_os = "android")]
fn android_log(level: log::Level, message: &str) {
    #[link(name = "log")]
    unsafe extern "C" {
        fn __android_log_write(
            priority: i32,
            tag: *const std::ffi::c_char,
            text: *const std::ffi::c_char,
        ) -> i32;
    }
    let priority = match level {
        log::Level::Error => 6,
        log::Level::Warn => 5,
        log::Level::Info => 4,
        log::Level::Debug => 3,
        log::Level::Trace => 2,
    };
    if let Ok(text) = std::ffi::CString::new(message) {
        // SAFETY: both pointers are valid NUL-terminated strings for this synchronous call.
        unsafe {
            __android_log_write(priority, c"tape".as_ptr(), text.as_ptr());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_complete_recent_lines_within_budget() {
        let mut log = VecDeque::new();
        append(&mut log, "old 🎵\n");
        let line = format!("{}\n", "é".repeat(LIMIT / 2 - 1));
        append(&mut log, &line);
        append(&mut log, &"x".repeat(LIMIT + 1));
        assert_eq!(log.make_contiguous(), line.as_bytes());
    }
}
