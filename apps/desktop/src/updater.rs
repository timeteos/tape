//! Desktop release update checker and self-updater.
//!
//! On startup (when running a packaged release build and not `--offline`), Tape
//! queries GitLab's latest release endpoint. On Linux and Windows (`x86_64`)
//! and macOS (`aarch64`), newer releases are downloaded, verified with
//! pure-Rust CNSA 2.0 ML-DSA-87 + SHA-512, checked against a signed
//! `# tape-release:` header to prevent rollback attacks, and atomically
//! installed without touching user library data. The Microsoft Store updates
//! its own package, so that copy neither checks nor installs releases.

#[cfg(any(
    all(target_os = "linux", target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64"),
    all(target_os = "windows", target_arch = "x86_64"),
))]
mod install;

#[cfg(all(target_os = "windows", target_arch = "x86_64"))]
mod windows;

#[cfg(all(target_os = "windows", target_arch = "x86_64"))]
pub use windows::handle_startup as windows_startup;
#[cfg(all(target_os = "windows", target_arch = "x86_64"))]
pub(crate) use windows::store_managed;

/// Whether a store installed this copy and keeps it up to date.
#[cfg(not(all(target_os = "windows", target_arch = "x86_64")))]
pub(crate) fn store_managed() -> bool {
    false
}

#[cfg(any(test, all(target_os = "macos", target_arch = "aarch64")))]
use std::path::Path;
#[cfg(any(
    test,
    all(target_os = "linux", target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64"),
))]
use std::path::PathBuf;

use serde::Deserialize;

/// Release tag embedded at compile time (e.g. `v2026.12.13-42`), empty on dev builds.
pub const CURRENT_RELEASE_TAG: &str = env!("TAPE_RELEASE_TAG");
/// Git commit SHA embedded at compile time, if available.
pub const CURRENT_COMMIT_SHA: &str = env!("TAPE_COMMIT_SHA");

const DEFAULT_API_URL: &str =
    "https://gitlab.com/api/v4/projects/81017727/releases/permalink/latest";
const RELEASES_PAGE_URL: &str = "https://gitlab.com/timete_OS/tape/-/releases";

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
const PLATFORM_ARCHIVE_NAME: &str = "tape-linux-x86_64.tar.gz";
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
const PLATFORM_ARCHIVE_NAME: &str = "tape-macos-arm64.dmg";
#[cfg(all(target_os = "windows", target_arch = "x86_64"))]
const PLATFORM_ARCHIVE_NAME: &str = "tape-windows-x86_64.exe";

/// Version string shown by `--version`.
pub fn cli_version() -> &'static str {
    if !CURRENT_RELEASE_TAG.is_empty() {
        CURRENT_RELEASE_TAG
    } else {
        env!("CARGO_PKG_VERSION")
    }
}

/// Human-readable description of the currently running build shown in Settings.
pub(crate) fn current_version_summary() -> String {
    format_current_version(
        CURRENT_RELEASE_TAG,
        CURRENT_COMMIT_SHA,
        env!("CARGO_PKG_VERSION"),
    )
}

fn format_current_version(release_tag: &str, commit_sha: &str, pkg_version: &str) -> String {
    let short_sha = short_commit(commit_sha);
    if !release_tag.is_empty() {
        match short_sha {
            Some(sha) => format!("{release_tag} · commit {sha}"),
            None => release_tag.to_owned(),
        }
    } else {
        match short_sha {
            Some(sha) => format!("Development build · commit {sha}"),
            None => format!("Development build ({pkg_version})"),
        }
    }
}

/// Human-readable description of a release available to upgrade to.
pub(crate) fn format_release_summary(release: &ReleaseInfo) -> String {
    let mut parts = vec![release.tag.clone()];
    if let Some(date) = release.released_at.as_deref().and_then(format_release_date) {
        parts.push(date.to_owned());
    }
    if let Some(sha) = release.commit_sha.as_deref().and_then(short_commit) {
        parts.push(format!("commit {sha}"));
    }
    parts.join(" · ")
}

fn short_commit(sha: &str) -> Option<&str> {
    let trimmed = sha.trim();
    if trimmed.is_empty() {
        None
    } else {
        let len = trimmed.len().min(8);
        trimmed.get(..len)
    }
}

fn format_release_date(raw: &str) -> Option<&str> {
    let date = raw.trim().get(..10)?;
    let bytes = date.as_bytes();
    if bytes.len() == 10
        && bytes[4] == b'-'
        && bytes[7] == b'-'
        && bytes
            .iter()
            .enumerate()
            .all(|(i, b)| i == 4 || i == 7 || b.is_ascii_digit())
    {
        Some(date)
    } else {
        None
    }
}

fn platform_archive_name() -> Option<&'static str> {
    #[cfg(any(
        all(target_os = "linux", target_arch = "x86_64"),
        all(target_os = "macos", target_arch = "aarch64"),
        all(target_os = "windows", target_arch = "x86_64"),
    ))]
    {
        Some(PLATFORM_ARCHIVE_NAME)
    }
    #[cfg(not(any(
        all(target_os = "linux", target_arch = "x86_64"),
        all(target_os = "macos", target_arch = "aarch64"),
        all(target_os = "windows", target_arch = "x86_64"),
    )))]
    {
        None
    }
}

/// Explains why this running binary cannot update in place, or `None` if it can.
fn self_update_block_reason() -> Option<&'static str> {
    #[cfg(any(
        all(target_os = "linux", target_arch = "x86_64"),
        all(target_os = "windows", target_arch = "x86_64"),
    ))]
    {
        if CURRENT_RELEASE_TAG.is_empty() {
            Some(
                "Development builds cannot update in place. Download the release package to install it.",
            )
        } else {
            None
        }
    }
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    {
        if CURRENT_RELEASE_TAG.is_empty() {
            return Some(
                "Development builds cannot update in place. Download the release package to install it.",
            );
        }
        let Ok(exe_path) = std::env::current_exe() else {
            return Some("In-place updates require running Tape from Tape.app.");
        };
        let Some(app_bundle) = macos_app_bundle_path(&exe_path) else {
            return Some("In-place updates require running Tape from Tape.app.");
        };
        if is_read_only_macos_bundle(&app_bundle) {
            return Some("Move Tape.app to Applications to enable in-place updates.");
        }
        None
    }
    #[cfg(not(any(
        all(target_os = "linux", target_arch = "x86_64"),
        all(target_os = "macos", target_arch = "aarch64"),
        all(target_os = "windows", target_arch = "x86_64"),
    )))]
    {
        Some(
            "In-place updates are available on macOS (Apple Silicon), Linux (x86_64), and Windows (x86_64).",
        )
    }
}

/// Whether `release` can be downloaded and installed in place right now.
pub(crate) fn can_install_release(release: &ReleaseInfo) -> bool {
    release.has_platform_package && self_update_block_reason().is_none()
}

/// Explains why `release` requires a manual download instead of in-place install.
pub(crate) fn manual_update_note(release: &ReleaseInfo) -> Option<&'static str> {
    if !release.has_platform_package {
        return Some(if cfg!(target_os = "macos") {
            "No macOS package is attached to this release yet."
        } else if cfg!(target_os = "linux") {
            "No Linux package is attached to this release yet."
        } else {
            "No package for this platform is attached to this release."
        });
    }
    self_update_block_reason()
}

/// Given `/path/to/Tape.app/Contents/MacOS/tape`, returns `/path/to/Tape.app`.
#[cfg(any(test, all(target_os = "macos", target_arch = "aarch64")))]
fn macos_app_bundle_path(exe_path: &Path) -> Option<PathBuf> {
    let macos_dir = exe_path.parent()?;
    if macos_dir.file_name()? != "MacOS" {
        return None;
    }
    let contents_dir = macos_dir.parent()?;
    if contents_dir.file_name()? != "Contents" {
        return None;
    }
    let app_bundle = contents_dir.parent()?;
    if app_bundle.extension()? != "app" {
        return None;
    }
    Some(app_bundle.to_path_buf())
}

#[cfg(any(test, all(target_os = "macos", target_arch = "aarch64")))]
fn is_read_only_macos_bundle(app_bundle: &Path) -> bool {
    let text = app_bundle.to_string_lossy();
    app_bundle.starts_with("/Volumes/Tape") || text.contains("/AppTranslocation/")
}

/// Whether Tape should automatically check for updates at startup.
pub(crate) fn should_check_on_startup(enabled: bool) -> bool {
    if !enabled || store_managed() || std::env::var_os("TAPE_NO_UPDATE_CHECK").is_some() {
        return false;
    }
    !CURRENT_RELEASE_TAG.is_empty()
        || std::env::var_os("TAPE_UPDATE_API_URL").is_some()
        || std::env::var_os("TAPE_CHECK_UPDATES").is_some()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ReleaseInfo {
    pub(crate) tag: String,
    pub(crate) commit_sha: Option<String>,
    pub(crate) released_at: Option<String>,
    pub(crate) release_url: String,
    pub(crate) has_platform_package: bool,
}

#[derive(Debug)]
pub(crate) enum UpdateState {
    Idle,
    Checking,
    UpToDate,
    Available(ReleaseInfo),
    Installing(ReleaseInfo),
    ReadyToRestart {
        release: ReleaseInfo,
    },
    Failed {
        release: Option<ReleaseInfo>,
        message: String,
    },
}

#[derive(Debug)]
pub(crate) struct InstalledUpdate {
    pub(crate) restart_target: RestartTarget,
}

#[derive(Debug)]
pub(crate) enum RestartTarget {
    #[cfg(any(
        all(target_os = "linux", target_arch = "x86_64"),
        all(target_os = "macos", target_arch = "aarch64"),
    ))]
    Installed(PathBuf),
    #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
    Staged(windows::PreparedUpdate),
}

/// Work to finish after the desktop window and library close.
#[derive(Debug)]
pub struct RestartPlan {
    pub(crate) target: RestartTarget,
    pub(crate) restart: bool,
}

impl RestartPlan {
    pub fn finish(self) -> Result<(), String> {
        match self.target {
            #[cfg(any(
                all(target_os = "linux", target_arch = "x86_64"),
                all(target_os = "macos", target_arch = "aarch64"),
            ))]
            RestartTarget::Installed(exe) => {
                use std::os::unix::process::CommandExt;

                if !self.restart {
                    return Ok(());
                }
                log::info!("restarting Tape into updated binary {}", exe.display());
                let error = std::process::Command::new(&exe)
                    .args(std::env::args_os().skip(1))
                    .exec();
                Err(format!(
                    "failed to restart Tape ({}): {error}",
                    exe.display()
                ))
            }
            #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
            RestartTarget::Staged(update) => update.start(self.restart),
        }
    }
}

#[derive(Debug, Deserialize)]
struct GitLabRelease {
    tag_name: String,
    #[serde(default)]
    released_at: Option<String>,
    #[serde(default)]
    commit: Option<GitLabCommit>,
    #[serde(default)]
    assets: Option<GitLabAssets>,
    #[serde(rename = "_links", default)]
    links: Option<GitLabLinks>,
}

#[derive(Debug, Deserialize)]
struct GitLabCommit {
    id: String,
}

#[derive(Debug, Deserialize)]
struct GitLabAssets {
    #[serde(default)]
    links: Vec<GitLabAssetLink>,
}

#[derive(Debug, Deserialize)]
struct GitLabAssetLink {
    name: String,
}

#[derive(Debug, Deserialize)]
struct GitLabLinks {
    #[serde(rename = "self")]
    self_url: Option<String>,
}

fn update_api_url() -> String {
    std::env::var("TAPE_UPDATE_API_URL")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| DEFAULT_API_URL.to_owned())
}

/// Checks GitLab for a newer release than the currently running binary.
pub(crate) fn check_for_update() -> Result<Option<ReleaseInfo>, String> {
    crate::http::block_on(check_for_update_from(
        &update_api_url(),
        CURRENT_RELEASE_TAG,
        CURRENT_COMMIT_SHA,
    ))
}

async fn check_for_update_from(
    api_url: &str,
    current_tag: &str,
    current_commit: &str,
) -> Result<Option<ReleaseInfo>, String> {
    let client = crate::http::client()?;
    let response = client
        .get(api_url)
        .send()
        .await
        .map_err(|error| format!("could not reach update server: {error}"))?;

    if response.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    if !response.status().is_success() {
        return Err(format!(
            "update check failed with HTTP {}",
            response.status().as_u16()
        ));
    }

    let release: GitLabRelease = response
        .json()
        .await
        .map_err(|error| format!("invalid release metadata: {error}"))?;

    let latest_tag = release.tag_name.trim();
    if parse_tag(latest_tag).is_none() {
        return Err(format!("unrecognized release tag: {latest_tag}"));
    }

    let latest_commit = release.commit.as_ref().map(|commit| commit.id.as_str());
    if !is_newer(latest_tag, latest_commit, current_tag, current_commit) {
        return Ok(None);
    }

    let has_platform_package = platform_archive_name().is_some_and(|archive| {
        release
            .assets
            .as_ref()
            .is_some_and(|assets| assets.links.iter().any(|link| link.name == archive))
    });

    let release_url = release
        .links
        .and_then(|links| links.self_url)
        .unwrap_or_else(|| format!("{RELEASES_PAGE_URL}/{latest_tag}"));

    Ok(Some(ReleaseInfo {
        tag: latest_tag.to_owned(),
        commit_sha: release.commit.map(|commit| commit.id),
        released_at: release.released_at,
        release_url,
        has_platform_package,
    }))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ParsedTag {
    /// Automated main-branch release: `vYYYY.MM.DD-IID`.
    CalVer {
        year: u32,
        month: u32,
        day: u32,
        iid: u64,
    },
    /// Semantic version release: `vMAJOR.MINOR.PATCH`.
    SemVer { major: u64, minor: u64, patch: u64 },
}

fn parse_tag(raw: &str) -> Option<ParsedTag> {
    let body = raw.trim().strip_prefix('v').unwrap_or(raw.trim());
    if body.is_empty() || body.contains('/') || body.contains("..") {
        return None;
    }
    if let Some((date_part, iid_part)) = body.split_once('-') {
        let mut parts = date_part.split('.');
        let year = parts.next()?.parse::<u32>().ok()?;
        let month = parts.next()?.parse::<u32>().ok()?;
        let day = parts.next()?.parse::<u32>().ok()?;
        if parts.next().is_some() {
            return None;
        }
        let iid = iid_part.parse::<u64>().ok()?;
        return Some(ParsedTag::CalVer {
            year,
            month,
            day,
            iid,
        });
    }

    let mut parts = body.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next()?.parse::<u64>().ok()?;
    let patch = parts.next()?.parse::<u64>().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some(ParsedTag::SemVer {
        major,
        minor,
        patch,
    })
}

/// Returns `true` only when `latest_tag` parses cleanly and represents a newer
/// release than the currently running binary (never triggers a downgrade).
/// Once on a SemVer release, automated CalVer main builds are intentionally
/// ignored so stable builds do not switch back to rolling builds.
pub(crate) fn is_newer(
    latest_tag: &str,
    latest_commit: Option<&str>,
    current_tag: &str,
    current_commit: &str,
) -> bool {
    let latest_tag = latest_tag.trim();
    let current_tag = current_tag.trim();
    let Some(latest_parsed) = parse_tag(latest_tag) else {
        return false;
    };
    if latest_tag == current_tag {
        return false;
    }
    if !current_commit.is_empty()
        && let Some(commit) = latest_commit
        && commit.eq_ignore_ascii_case(current_commit)
    {
        return false;
    }
    if current_tag.is_empty() {
        return true;
    }

    match (parse_tag(current_tag), latest_parsed) {
        (
            Some(ParsedTag::CalVer {
                year: cy,
                month: cm,
                day: cd,
                iid: ci,
            }),
            ParsedTag::CalVer {
                year: ly,
                month: lm,
                day: ld,
                iid: li,
            },
        ) => (ly, lm, ld, li) > (cy, cm, cd, ci),
        (
            Some(ParsedTag::SemVer {
                major: cma,
                minor: cmi,
                patch: cp,
            }),
            ParsedTag::SemVer {
                major: lma,
                minor: lmi,
                patch: lp,
            },
        ) => (lma, lmi, lp) > (cma, cmi, cp),
        // Transitioning from automated CalVer dev releases to SemVer releases.
        (Some(ParsedTag::CalVer { .. }), ParsedTag::SemVer { .. }) => true,
        _ => false,
    }
}

/// Downloads and verifies a release, then installs it or stages it for shutdown.
#[cfg(any(
    all(target_os = "linux", target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64"),
))]
pub(crate) fn install_update(release: ReleaseInfo) -> Result<InstalledUpdate, String> {
    install::install_update(release)
}

#[cfg(all(target_os = "windows", target_arch = "x86_64"))]
pub(crate) fn install_update(release: ReleaseInfo) -> Result<InstalledUpdate, String> {
    windows::prepare(release)
}

#[cfg(not(any(
    all(target_os = "linux", target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64"),
    all(target_os = "windows", target_arch = "x86_64"),
)))]
pub(crate) fn install_update(_release: ReleaseInfo) -> Result<InstalledUpdate, String> {
    Err("In-place updates are unavailable on this platform.".to_owned())
}

#[cfg(test)]
mod tests;
