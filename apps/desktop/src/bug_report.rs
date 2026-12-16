//! Sending a bug report: what the user wrote, this build's version and
//! system, and the recent log if they agreed, to Tape's bug-report endpoint.
//! The endpoint (`infra/ingest`) files it as a confidential GitLab issue; its
//! request format is at the top of `infra/ingest/bug-report/index.mjs`.

use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

use crate::updater::CURRENT_RELEASE_TAG;

/// `tofu -chdir=infra/ingest output bug_report_url`
const ENDPOINT: &str = "https://4otj4o7q3k6bd5vnk6mkf4gcde0mjbwq.lambda-url.eu-west-3.on.aws/";

/// The most the endpoint takes, in bytes of JSON.
const MAX_BODY_BYTES: usize = 64 * 1024;
/// The longest title, message and contact the endpoint takes, in characters.
pub(crate) const MAX_TITLE_CHARS: usize = 120;
pub(crate) const MAX_MESSAGE_CHARS: usize = 20_000;
pub(crate) const MAX_CONTACT_CHARS: usize = 320;

/// A report, as the endpoint takes it.
#[derive(Debug, Clone, Serialize)]
pub(crate) struct BugReport {
    title: String,
    message: String,
    app_version: String,
    platform: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    os_version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    contact: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    log: Option<String>,
}

impl BugReport {
    /// What the user wrote, with this build and system; `log` is the recent
    /// log, if they agreed to send it.
    pub(crate) fn new(title: &str, message: &str, contact: &str, log: Option<String>) -> Self {
        let contact = contact.trim();
        Self {
            title: title.trim().to_owned(),
            message: message.trim().to_owned(),
            app_version: app_version(),
            platform: std::env::consts::OS,
            os_version: os_version().clone(),
            contact: (!contact.is_empty()).then(|| contact.to_owned()),
            log: log.filter(|log| !log.trim().is_empty()),
        }
    }

    /// The JSON body, under [`MAX_BODY_BYTES`]: the oldest lines of the log
    /// go first.
    fn body(mut self) -> Result<Vec<u8>, String> {
        loop {
            let body = serde_json::to_vec(&self).map_err(|error| error.to_string())?;
            if body.len() <= MAX_BODY_BYTES {
                return Ok(body);
            }
            let Some(log) = self.log.as_mut() else {
                return Err("The message is too long to send.".to_owned());
            };
            let cut = log.ceil_char_boundary(log.len() / 4);
            let at = log[cut..]
                .find('\n')
                .map_or(log.len(), |index| cut + index + 1);
            log.drain(..at);
            if log.is_empty() {
                self.log = None;
            }
        }
    }
}

/// Sends `report`. Blocks: call it through [`crate::http::run_on_thread`].
pub(crate) fn send(report: BugReport) -> Result<(), String> {
    let body = report.body()?;
    crate::http::block_on(async move {
        let response = crate::http::client()?
            .post(ENDPOINT)
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .body(body)
            .send()
            .await
            .map_err(|error| {
                log::warn!("bug report not sent: {error}");
                "Tape could not reach the report server. Check the connection and try again."
                    .to_owned()
            })?;
        let status = response.status();
        if status.is_success() {
            return Ok(());
        }
        #[derive(Deserialize)]
        struct Refusal {
            error: String,
        }
        let refusal = response
            .text()
            .await
            .ok()
            .and_then(|text| serde_json::from_str::<Refusal>(&text).ok());
        log::warn!(
            "bug report refused ({status}): {}",
            refusal
                .as_ref()
                .map_or("", |refusal| refusal.error.as_str())
        );
        Err(match refusal {
            Some(refusal) if status.is_client_error() => {
                format!("The report server refused the report: {}.", refusal.error)
            }
            _ => {
                format!("The report server could not take the report ({status}). Try again later.")
            }
        })
    })
}

/// This build: its release tag, or `dev` for a build without one.
pub(crate) fn app_version() -> String {
    if CURRENT_RELEASE_TAG.is_empty() {
        "dev".to_owned()
    } else {
        CURRENT_RELEASE_TAG.to_owned()
    }
}

/// The system's name and version, and the processor's architecture.
pub(crate) fn os_version() -> &'static Option<String> {
    static OS_VERSION: OnceLock<Option<String>> = OnceLock::new();
    OS_VERSION.get_or_init(|| {
        let name = system_name()?;
        let mut version = format!("{name} ({})", std::env::consts::ARCH);
        version.truncate(version.floor_char_boundary(128));
        Some(version)
    })
}

#[cfg(target_os = "linux")]
fn system_name() -> Option<String> {
    let release = std::fs::read_to_string("/etc/os-release").ok()?;
    release.lines().find_map(|line| {
        let value = line.strip_prefix("PRETTY_NAME=")?;
        Some(value.trim_matches('"').to_owned())
    })
}

#[cfg(target_os = "macos")]
fn system_name() -> Option<String> {
    let output = std::process::Command::new("sw_vers")
        .arg("-productVersion")
        .output()
        .ok()?;
    let version = String::from_utf8(output.stdout).ok()?;
    Some(format!("macOS {}", version.trim()))
}

#[cfg(target_os = "windows")]
fn system_name() -> Option<String> {
    let key = windows_registry::LOCAL_MACHINE
        .open(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion")
        .ok()?;
    let version = key.get_string("DisplayVersion").ok()?;
    let build = key.get_string("CurrentBuildNumber").ok()?;
    let revision = key.get_u32("UBR").ok()?;
    Some(format!("Windows {version} (build {build}.{revision})"))
}

#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
fn system_name() -> Option<String> {
    None
}

#[cfg(test)]
mod tests;
