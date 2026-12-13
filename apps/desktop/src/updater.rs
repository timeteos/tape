//! Desktop release update checker and self-updater.
//!
//! On startup (when running a packaged release build and not `--offline`), Tape
//! queries GitLab's latest release endpoint. On Linux `x86_64`, newer releases
//! are downloaded, cryptographically verified (CNSA 2.0 ML-DSA-87 + SHA-512,
//! falling back to RSA-8192 PSS + SHA-512 with a warning on OpenSSL < 3.5),
//! checked against a signed `# tape-release:` header to prevent rollback
//! attacks, and atomically installed in the background without touching user
//! library data.

use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::{self, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use serde::Deserialize;
use sha2::{Digest, Sha512};

/// Release tag embedded at compile time (e.g. `v2026.12.13-42`), empty on dev builds.
pub const CURRENT_RELEASE_TAG: &str = env!("TAPE_RELEASE_TAG");
/// Git commit SHA embedded at compile time, if available.
pub const CURRENT_COMMIT_SHA: &str = env!("TAPE_COMMIT_SHA");

const DEFAULT_API_URL: &str =
    "https://gitlab.com/api/v4/projects/81017727/releases/permalink/latest";
const DEFAULT_DOWNLOAD_BASE_URL: &str = "https://gitlab.com/timete_OS/tape/-/releases";
const RELEASES_PAGE_URL: &str = "https://gitlab.com/timete_OS/tape/-/releases";

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
const LINUX_ARCHIVE_NAME: &str = "tape-linux-x86_64.tar.gz";
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
const MAX_MANIFEST_BYTES: u64 = 512 * 1024;
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
const MAX_SIGNATURE_BYTES: u64 = 64 * 1024;
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
const MAX_ARCHIVE_BYTES: u64 = 256 * 1024 * 1024;

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
const RELEASE_SIGNING_PUB: &str = include_str!("../../../ci/release-signing.pub");
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
const RELEASE_SIGNING_RSA_PUB: &str = include_str!("../../../ci/release-signing-rsa.pub");

/// Version string shown by `--version`.
pub fn cli_version() -> &'static str {
    if !CURRENT_RELEASE_TAG.is_empty() {
        CURRENT_RELEASE_TAG
    } else {
        env!("CARGO_PKG_VERSION")
    }
}

/// Human-readable version shown in Settings.
pub(crate) fn display_version() -> String {
    if !CURRENT_RELEASE_TAG.is_empty() {
        CURRENT_RELEASE_TAG.to_owned()
    } else if CURRENT_COMMIT_SHA.len() >= 8 {
        format!("Development build ({})", &CURRENT_COMMIT_SHA[..8])
    } else {
        format!("Development build ({})", env!("CARGO_PKG_VERSION"))
    }
}

/// Whether this running binary supports in-place self-updates.
pub(crate) const fn can_self_update() -> bool {
    cfg!(all(target_os = "linux", target_arch = "x86_64")) && !CURRENT_RELEASE_TAG.is_empty()
}

/// Whether Tape should automatically check for updates at startup.
pub(crate) fn should_check_on_startup(enabled: bool) -> bool {
    if !enabled || std::env::var_os("TAPE_NO_UPDATE_CHECK").is_some() {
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
    pub(crate) release_url: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum UpdateState {
    Idle,
    Checking,
    UpToDate,
    Available(ReleaseInfo),
    Installing(ReleaseInfo),
    ReadyToRestart {
        release: ReleaseInfo,
        restart_exe: PathBuf,
        used_rsa_fallback: bool,
    },
    Failed {
        release: Option<ReleaseInfo>,
        message: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct InstalledUpdate {
    pub(crate) restart_exe: PathBuf,
    pub(crate) used_rsa_fallback: bool,
}

#[derive(Debug, Deserialize)]
struct GitLabRelease {
    tag_name: String,
    #[serde(default)]
    commit: Option<GitLabCommit>,
    #[serde(rename = "_links", default)]
    links: Option<GitLabLinks>,
}

#[derive(Debug, Deserialize)]
struct GitLabCommit {
    id: String,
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

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn download_base_url() -> String {
    std::env::var("TAPE_UPDATE_DOWNLOAD_BASE_URL")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| DEFAULT_DOWNLOAD_BASE_URL.to_owned())
}

fn http_client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .user_agent(format!(
            "Tape/{} (+https://gitlab.com/timete_OS/tape)",
            cli_version()
        ))
        .connect_timeout(Duration::from_secs(15))
        .read_timeout(Duration::from_secs(30))
        .build()
        .map_err(|error| format!("failed to initialize HTTP client: {error}"))
}

fn run_async<F, T>(future: F) -> Result<T, String>
where
    F: std::future::Future<Output = Result<T, String>>,
{
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| format!("failed to start update runtime: {error}"))?;
    runtime.block_on(future)
}

/// Runs a blocking update operation on a dedicated OS thread (never holding a
/// GPUI background-executor worker across slow network I/O).
pub(crate) async fn run_on_thread<T, F>(work: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, String> + Send + 'static,
{
    let (tx, rx) = tokio::sync::oneshot::channel();
    std::thread::Builder::new()
        .name("tape-updater".to_owned())
        .spawn(move || {
            let _ = tx.send(work());
        })
        .map_err(|error| format!("failed to start updater thread: {error}"))?;
    rx.await
        .map_err(|_| "updater thread exited unexpectedly".to_owned())?
}

/// Checks GitLab for a newer release than the currently running binary.
pub(crate) fn check_for_update() -> Result<Option<ReleaseInfo>, String> {
    run_async(check_for_update_from(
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
    let client = http_client()?;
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

    let release_url = release
        .links
        .and_then(|links| links.self_url)
        .unwrap_or_else(|| format!("{RELEASES_PAGE_URL}/{latest_tag}"));

    Ok(Some(ReleaseInfo {
        tag: latest_tag.to_owned(),
        commit_sha: release.commit.map(|commit| commit.id),
        release_url,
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

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
struct InstallTarget<'a> {
    current_tag: &'a str,
    current_commit: &'a str,
    download_base: &'a str,
    mldsa_pub_pem: &'a str,
    rsa_pub_pem: &'a str,
    prefer_mldsa: bool,
    exe_path: &'a Path,
    assets_dir: &'a Path,
    icon_path: Option<&'a Path>,
}

/// Downloads, cryptographically verifies, and atomically installs `release`.
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
pub(crate) fn install_update(release: ReleaseInfo) -> Result<InstalledUpdate, String> {
    if CURRENT_RELEASE_TAG.is_empty() {
        return Err("Development builds cannot self-update.".to_owned());
    }
    let exe_path = std::env::current_exe()
        .map_err(|error| format!("could not locate current executable: {error}"))?;
    let assets_dir = crate::assets::install_assets_dir(&exe_path)
        .ok_or_else(|| "could not determine XDG data directory".to_owned())?;
    let icon_path = crate::assets::xdg_data_home().map(|data| {
        data.join("icons/hicolor/scalable/apps")
            .join(format!("{}.svg", crate::DESKTOP_APP_ID))
    });
    let download_base = download_base_url();
    let target = InstallTarget {
        current_tag: CURRENT_RELEASE_TAG,
        current_commit: CURRENT_COMMIT_SHA,
        download_base: &download_base,
        mldsa_pub_pem: RELEASE_SIGNING_PUB,
        rsa_pub_pem: RELEASE_SIGNING_RSA_PUB,
        prefer_mldsa: openssl_supports_mldsa87(),
        exe_path: &exe_path,
        assets_dir: &assets_dir,
        icon_path: icon_path.as_deref(),
    };
    run_async(install_update_into(&release, &target))
}

#[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
pub(crate) fn install_update(_release: ReleaseInfo) -> Result<InstalledUpdate, String> {
    Err("Automatic updates are currently supported on Linux (x86_64) only.".to_owned())
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
async fn install_update_into(
    release: &ReleaseInfo,
    target: &InstallTarget<'_>,
) -> Result<InstalledUpdate, String> {
    if parse_tag(&release.tag).is_none() {
        return Err(format!("invalid release tag: {}", release.tag));
    }

    let exe_dir = target
        .exe_path
        .parent()
        .ok_or_else(|| format!("invalid executable path: {}", target.exe_path.display()))?;
    ensure_dir_writable(exe_dir).map_err(|error| {
        format!(
            "cannot update {}: {error}. Reinstall Tape for your user or update via your package manager.",
            target.exe_path.display()
        )
    })?;

    let tmp = tempfile::tempdir()
        .map_err(|error| format!("failed to create temporary directory: {error}"))?;
    let downloads_url = format!(
        "{}/{}/downloads",
        target.download_base.trim_end_matches('/'),
        release.tag
    );

    let client = http_client()?;
    let sums_path = tmp.path().join("SHA512SUMS");

    // 1. Download and verify the signed manifest BEFORE downloading the large archive.
    download_to_file(
        &client,
        &format!("{downloads_url}/SHA512SUMS"),
        &sums_path,
        MAX_MANIFEST_BYTES,
    )
    .await?;

    let used_rsa_fallback = if target.prefer_mldsa {
        let sig_path = tmp.path().join("SHA512SUMS.sig");
        download_to_file(
            &client,
            &format!("{downloads_url}/SHA512SUMS.sig"),
            &sig_path,
            MAX_SIGNATURE_BYTES,
        )
        .await?;
        let pub_path = tmp.path().join("release-signing.pub");
        fs::write(&pub_path, target.mldsa_pub_pem)
            .map_err(|error| format!("failed to write public key: {error}"))?;
        verify_mldsa87(&pub_path, &sums_path, &sig_path)?;
        false
    } else {
        log::warn!(
            "local OpenSSL does not support ML-DSA-87 (OpenSSL 3.5+ required); falling back to classical RSA-8192 (PSS + SHA-512) verification"
        );
        let sig_path = tmp.path().join("SHA512SUMS.rsa.sig");
        download_to_file(
            &client,
            &format!("{downloads_url}/SHA512SUMS.rsa.sig"),
            &sig_path,
            MAX_SIGNATURE_BYTES,
        )
        .await?;
        let pub_path = tmp.path().join("release-signing-rsa.pub");
        fs::write(&pub_path, target.rsa_pub_pem)
            .map_err(|error| format!("failed to write RSA public key: {error}"))?;
        verify_rsa_pss(&pub_path, &sums_path, &sig_path)?;
        true
    };

    // 2. Verify signed release metadata to prevent rollback / tag-spoofing attacks.
    let manifest = fs::read_to_string(&sums_path)
        .map_err(|error| format!("failed reading SHA512SUMS: {error}"))?;
    verify_signed_release_header(
        &manifest,
        &release.tag,
        target.current_tag,
        target.current_commit,
    )?;

    // 3. Stream-download the archive with a size cap and verify its SHA-512 hash.
    let archive_path = tmp.path().join(LINUX_ARCHIVE_NAME);
    download_to_file(
        &client,
        &format!("{downloads_url}/{LINUX_ARCHIVE_NAME}"),
        &archive_path,
        MAX_ARCHIVE_BYTES,
    )
    .await?;
    verify_sha512_manifest(&manifest, &archive_path, LINUX_ARCHIVE_NAME)?;

    // 4. Unpack, stage both binary and assets, and swap atomically.
    let extract_dir = tmp.path().join("extract");
    extract_and_replace(
        &archive_path,
        &extract_dir,
        target.exe_path,
        target.assets_dir,
        target.icon_path,
    )?;

    Ok(InstalledUpdate {
        restart_exe: target.exe_path.to_path_buf(),
        used_rsa_fallback,
    })
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn verify_signed_release_header(
    manifest: &str,
    expected_tag: &str,
    current_tag: &str,
    current_commit: &str,
) -> Result<(), String> {
    let header = manifest
        .lines()
        .find_map(|line| line.strip_prefix("# tape-release:"))
        .ok_or_else(|| "signed SHA512SUMS is missing release metadata header".to_owned())?;
    let mut parts = header.split_whitespace();
    let signed_tag = parts
        .next()
        .ok_or_else(|| "signed SHA512SUMS release header has no tag".to_owned())?;
    let signed_commit = parts.next();

    if signed_tag != expected_tag {
        return Err(format!(
            "signed release tag '{signed_tag}' does not match expected '{expected_tag}'"
        ));
    }
    if !is_newer(signed_tag, signed_commit, current_tag, current_commit) {
        return Err(format!(
            "refusing to install non-newer signed release '{signed_tag}' over '{current_tag}'"
        ));
    }
    Ok(())
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
async fn download_to_file(
    client: &reqwest::Client,
    url: &str,
    dest: &Path,
    max_bytes: u64,
) -> Result<(), String> {
    let mut response = client
        .get(url)
        .send()
        .await
        .map_err(|error| format!("failed to download {url}: {error}"))?;
    if !response.status().is_success() {
        return Err(format!(
            "failed to download {url}: HTTP {}",
            response.status().as_u16()
        ));
    }
    if let Some(content_len) = response.content_length()
        && content_len > max_bytes
    {
        return Err(format!(
            "download {url} exceeds maximum allowed size ({content_len} > {max_bytes} bytes)"
        ));
    }

    let file = File::create(dest)
        .map_err(|error| format!("failed creating {}: {error}", dest.display()))?;
    let mut writer = BufWriter::new(file);
    let mut written: u64 = 0;

    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|error| format!("failed reading response from {url}: {error}"))?
    {
        written = written.saturating_add(chunk.len() as u64);
        if written > max_bytes {
            let _ = fs::remove_file(dest);
            return Err(format!(
                "download {url} exceeded maximum allowed size ({max_bytes} bytes)"
            ));
        }
        writer
            .write_all(&chunk)
            .map_err(|error| format!("failed writing {}: {error}", dest.display()))?;
    }
    writer
        .flush()
        .map_err(|error| format!("failed flushing {}: {error}", dest.display()))?;
    Ok(())
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn openssl_supports_mldsa87() -> bool {
    Command::new("openssl")
        .args(["list", "-signature-algorithms"])
        .output()
        .ok()
        .filter(|output| output.status.success())
        .map(|output| {
            String::from_utf8_lossy(&output.stdout)
                .to_ascii_lowercase()
                .contains("ml-dsa-87")
        })
        .unwrap_or(false)
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn verify_mldsa87(pub_path: &Path, sums_path: &Path, sig_path: &Path) -> Result<(), String> {
    let output = Command::new("openssl")
        .args(["pkeyutl", "-verify", "-pubin", "-inkey"])
        .arg(pub_path)
        .args(["-rawin", "-in"])
        .arg(sums_path)
        .arg("-sigfile")
        .arg(sig_path)
        .output()
        .map_err(|error| format!("failed to run openssl for ML-DSA-87 verification: {error}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "ML-DSA-87 signature verification failed: {}",
            stderr.trim()
        ));
    }
    Ok(())
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn verify_rsa_pss(pub_path: &Path, sums_path: &Path, sig_path: &Path) -> Result<(), String> {
    let output = Command::new("openssl")
        .args([
            "dgst",
            "-sha512",
            "-sigopt",
            "rsa_padding_mode:pss",
            "-sigopt",
            "rsa_pss_saltlen:digest",
            "-verify",
        ])
        .arg(pub_path)
        .arg("-signature")
        .arg(sig_path)
        .arg(sums_path)
        .output()
        .map_err(|error| format!("failed to run openssl for RSA-8192 verification: {error}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "RSA-8192 signature verification failed: {}",
            stderr.trim()
        ));
    }
    Ok(())
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn verify_sha512_manifest(
    manifest: &str,
    archive_path: &Path,
    archive_name: &str,
) -> Result<(), String> {
    let expected = manifest
        .lines()
        .find_map(|line| {
            let (hash, file) = line.split_once("  ")?;
            (file == archive_name).then_some(hash.trim())
        })
        .ok_or_else(|| format!("{archive_name} was not listed in SHA512SUMS"))?;

    let mut file = File::open(archive_path)
        .map_err(|error| format!("failed opening downloaded archive: {error}"))?;
    let mut hasher = Sha512::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let read = file
            .read(&mut buf)
            .map_err(|error| format!("failed reading downloaded archive: {error}"))?;
        if read == 0 {
            break;
        }
        hasher.update(&buf[..read]);
    }
    let digest = hasher.finalize();
    let mut actual = String::with_capacity(digest.len() * 2);
    for byte in digest {
        let _ = write!(&mut actual, "{byte:02x}");
    }

    if !actual.eq_ignore_ascii_case(expected) {
        return Err(format!("SHA-512 checksum mismatch for {archive_name}"));
    }
    Ok(())
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn ensure_dir_writable(dir: &Path) -> io::Result<()> {
    let probe = dir.join(format!(".tape-update-probe.{}", std::process::id()));
    File::create(&probe)?;
    let _ = fs::remove_file(&probe);
    Ok(())
}

/// Ensures every path component from `root` to `root/rel` exists and is not a symlink.
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn verify_no_symlinks(root: &Path, rel: &Path, expect_file: bool) -> Result<PathBuf, String> {
    let mut current = root.to_path_buf();
    let components: Vec<_> = rel.components().collect();
    for (index, comp) in components.iter().enumerate() {
        current.push(comp);
        let meta = fs::symlink_metadata(&current)
            .map_err(|_| format!("release archive is missing {}", rel.display()))?;
        if meta.file_type().is_symlink() {
            return Err(format!(
                "refusing symlink in release archive: {}",
                rel.display()
            ));
        }
        let is_last = index + 1 == components.len();
        if is_last && expect_file && !meta.is_file() {
            return Err(format!(
                "release archive {} is not a regular file",
                rel.display()
            ));
        } else if (!is_last || !expect_file) && !meta.is_dir() {
            return Err(format!(
                "release archive {} is not a directory",
                current.display()
            ));
        }
    }
    Ok(current)
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn extract_and_replace(
    archive_path: &Path,
    extract_dir: &Path,
    exe_path: &Path,
    assets_dir: &Path,
    icon_path: Option<&Path>,
) -> Result<(), String> {
    fs::create_dir_all(extract_dir)
        .map_err(|error| format!("failed creating extract directory: {error}"))?;
    let output = Command::new("tar")
        .args(["--no-same-owner", "--no-same-permissions", "-xzf"])
        .arg(archive_path)
        .arg("-C")
        .arg(extract_dir)
        .output()
        .map_err(|error| format!("failed to run tar: {error}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "failed to extract release archive: {}",
            stderr.trim()
        ));
    }

    let extracted_bin = verify_no_symlinks(extract_dir, Path::new("tape/bin/tape"), true)?;
    let extracted_assets =
        verify_no_symlinks(extract_dir, Path::new("tape/share/tape/assets"), false)?;
    let extracted_icon = verify_no_symlinks(
        extract_dir,
        Path::new("tape/share/tape/assets/brand/tape.svg"),
        true,
    )?;

    let pid = std::process::id();
    let exe_dir = exe_path
        .parent()
        .ok_or_else(|| format!("invalid executable path: {}", exe_path.display()))?;
    let assets_parent = assets_dir
        .parent()
        .ok_or_else(|| format!("invalid assets directory: {}", assets_dir.display()))?;
    fs::create_dir_all(assets_parent)
        .map_err(|error| format!("failed creating {}: {error}", assets_parent.display()))?;

    // 1. Stage BOTH binary and assets first so all heavy disk I/O finishes
    //    before touching the live installation.
    let stage_bin = exe_dir.join(format!(".tape-update-new.{pid}"));
    let _ = fs::remove_file(&stage_bin);
    copy_and_sync(&extracted_bin, &stage_bin, 0o755)
        .map_err(|error| format!("failed staging updated binary: {error}"))?;

    let stage_assets = assets_parent.join(format!(".assets-new.{pid}"));
    let backup_assets = assets_parent.join(format!(".assets-old.{pid}"));
    let _ = fs::remove_dir_all(&stage_assets);
    let _ = fs::remove_dir_all(&backup_assets);
    if let Err(error) = copy_dir_recursive(&extracted_assets, &stage_assets) {
        let _ = fs::remove_file(&stage_bin);
        let _ = fs::remove_dir_all(&stage_assets);
        return Err(format!("failed staging updated assets: {error}"));
    }

    // 2. Swap binary and assets back to back with atomic same-filesystem renames.
    if let Err(error) = fs::rename(&stage_bin, exe_path) {
        let _ = fs::remove_file(&stage_bin);
        let _ = fs::remove_dir_all(&stage_assets);
        return Err(format!("failed replacing {}: {error}", exe_path.display()));
    }

    let had_existing_assets = assets_dir.exists();
    if had_existing_assets && let Err(error) = fs::rename(assets_dir, &backup_assets) {
        let _ = fs::remove_dir_all(&stage_assets);
        return Err(format!("failed backing up existing assets: {error}"));
    }
    if let Err(error) = fs::rename(&stage_assets, assets_dir) {
        if had_existing_assets {
            let _ = fs::rename(&backup_assets, assets_dir);
        }
        let _ = fs::remove_dir_all(&stage_assets);
        return Err(format!(
            "failed installing assets into {}: {error}",
            assets_dir.display()
        ));
    }
    let _ = fs::remove_dir_all(&backup_assets);

    // 3. Atomically refresh the installed hicolor icon if present (never writing through symlinks).
    if let Some(icon_dest) = icon_path
        && let Ok(meta) = fs::symlink_metadata(icon_dest)
        && meta.is_file()
        && let Some(icon_dir) = icon_dest.parent()
    {
        let stage_icon = icon_dir.join(format!(".tape-icon-new.{pid}"));
        if copy_and_sync(&extracted_icon, &stage_icon, 0o644).is_ok() {
            let _ = fs::rename(&stage_icon, icon_dest);
        } else {
            let _ = fs::remove_file(&stage_icon);
        }
    }

    Ok(())
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn copy_and_sync(src: &Path, dst: &Path, mode: u32) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;

    let mut input = File::open(src)?;
    let mut output = File::create(dst)?;
    io::copy(&mut input, &mut output)?;
    output.sync_all()?;
    fs::set_permissions(dst, fs::Permissions::from_mode(mode))?;
    Ok(())
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn copy_dir_recursive(src: &Path, dst: &Path) -> io::Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let file_type = entry.file_type()?;
        if file_type.is_symlink() {
            continue;
        }
        let src_path = entry.path();
        let dst_path = dst.join(entry.file_name());
        if file_type.is_dir() {
            copy_dir_recursive(&src_path, &dst_path)?;
        } else if file_type.is_file() {
            fs::copy(&src_path, &dst_path)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
