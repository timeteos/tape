//! Release download, ML-DSA-87 + SHA-512 verification, and atomic platform installation.

use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::{self, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
#[cfg(unix)]
use std::process::Command;

use ml_dsa::{MlDsa87, Signature, VerifyingKey};
use pkcs8::DecodePublicKey;
use sha2::{Digest, Sha512};

#[cfg(unix)]
use super::{
    CURRENT_COMMIT_SHA, CURRENT_RELEASE_TAG, InstalledUpdate, PLATFORM_ARCHIVE_NAME, RestartTarget,
};
use super::{ReleaseInfo, is_newer, parse_tag};
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
use super::{is_read_only_macos_bundle, macos_app_bundle_path};

const DEFAULT_DOWNLOAD_BASE_URL: &str = "https://gitlab.com/timete_OS/tape/-/releases";
const MAX_MANIFEST_BYTES: u64 = 512 * 1024;
const MAX_SIGNATURE_BYTES: u64 = 64 * 1024;
const MAX_ARCHIVE_BYTES: u64 = 256 * 1024 * 1024;

pub(super) const RELEASE_SIGNING_PUB: &str = include_str!("../../../../ci/release-signing.pub");

pub(super) fn download_base_url() -> String {
    std::env::var("TAPE_UPDATE_DOWNLOAD_BASE_URL")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| DEFAULT_DOWNLOAD_BASE_URL.to_owned())
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
pub(super) struct InstallTarget<'a> {
    pub(super) current_tag: &'a str,
    pub(super) current_commit: &'a str,
    pub(super) download_base: &'a str,
    pub(super) mldsa_pub_pem: &'a str,
    pub(super) exe_path: &'a Path,
    pub(super) assets_dir: &'a Path,
    pub(super) icon_path: Option<&'a Path>,
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
pub(super) struct InstallTarget<'a> {
    pub(super) current_tag: &'a str,
    pub(super) current_commit: &'a str,
    pub(super) download_base: &'a str,
    pub(super) mldsa_pub_pem: &'a str,
    pub(super) app_bundle: &'a Path,
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
pub(super) fn install_update(release: ReleaseInfo) -> Result<InstalledUpdate, String> {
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
        exe_path: &exe_path,
        assets_dir: &assets_dir,
        icon_path: icon_path.as_deref(),
    };
    crate::http::block_on(install_update_into(&release, &target))
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
pub(super) fn install_update(release: ReleaseInfo) -> Result<InstalledUpdate, String> {
    if CURRENT_RELEASE_TAG.is_empty() {
        return Err("Development builds cannot self-update.".to_owned());
    }
    let exe_path = std::env::current_exe()
        .map_err(|error| format!("could not locate current executable: {error}"))?;
    let app_bundle = macos_app_bundle_path(&exe_path)
        .ok_or_else(|| "In-place updates require running Tape from Tape.app.".to_owned())?;
    if is_read_only_macos_bundle(&app_bundle) {
        return Err("Move Tape.app to Applications to enable in-place updates.".to_owned());
    }
    let download_base = download_base_url();
    let target = InstallTarget {
        current_tag: CURRENT_RELEASE_TAG,
        current_commit: CURRENT_COMMIT_SHA,
        download_base: &download_base,
        mldsa_pub_pem: RELEASE_SIGNING_PUB,
        app_bundle: &app_bundle,
    };
    crate::http::block_on(install_update_into(&release, &target))
}

pub(super) async fn download_and_verify_archive(
    release: &ReleaseInfo,
    current_tag: &str,
    current_commit: &str,
    download_base: &str,
    mldsa_pub_pem: &str,
    archive_name: &str,
    tmp_dir: &Path,
) -> Result<(PathBuf, String), String> {
    if parse_tag(&release.tag).is_none() {
        return Err(format!("invalid release tag: {}", release.tag));
    }

    let downloads_url = format!(
        "{}/{}/downloads",
        download_base.trim_end_matches('/'),
        release.tag
    );

    let client = crate::http::client()?;
    let sums_path = tmp_dir.join("SHA512SUMS");
    let sig_path = tmp_dir.join("SHA512SUMS.sig");

    // 1. Download and cryptographically verify the signed manifest BEFORE
    //    downloading the large platform archive.
    download_to_file(
        &client,
        &format!("{downloads_url}/SHA512SUMS"),
        &sums_path,
        MAX_MANIFEST_BYTES,
    )
    .await?;
    download_to_file(
        &client,
        &format!("{downloads_url}/SHA512SUMS.sig"),
        &sig_path,
        MAX_SIGNATURE_BYTES,
    )
    .await?;

    let sums_bytes =
        fs::read(&sums_path).map_err(|error| format!("failed reading SHA512SUMS: {error}"))?;
    let sig_bytes =
        fs::read(&sig_path).map_err(|error| format!("failed reading SHA512SUMS.sig: {error}"))?;
    verify_mldsa87(mldsa_pub_pem, &sums_bytes, &sig_bytes)?;

    // 2. Verify signed release metadata to prevent rollback / tag-spoofing attacks.
    let manifest = String::from_utf8(sums_bytes)
        .map_err(|error| format!("SHA512SUMS is not valid UTF-8: {error}"))?;
    verify_signed_release_header(&manifest, &release.tag, current_tag, current_commit)?;

    // 3. Ensure this platform's archive is listed in the signed manifest before downloading.
    let expected_hash = expected_sha512_from_manifest(&manifest, archive_name)?.to_owned();

    // 4. Stream-download the archive with a size cap and verify its SHA-512 hash.
    let archive_path = tmp_dir.join(archive_name);
    download_to_file(
        &client,
        &format!("{downloads_url}/{archive_name}"),
        &archive_path,
        MAX_ARCHIVE_BYTES,
    )
    .await?;
    verify_file_sha512(&archive_path, &expected_hash, archive_name)?;

    Ok((archive_path, expected_hash))
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
pub(super) async fn install_update_into(
    release: &ReleaseInfo,
    target: &InstallTarget<'_>,
) -> Result<InstalledUpdate, String> {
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

    let tmp = private_tempdir(".tape-update-", None)
        .map_err(|error| format!("failed to create temporary directory: {error}"))?;
    let (archive_path, _) = download_and_verify_archive(
        release,
        target.current_tag,
        target.current_commit,
        target.download_base,
        target.mldsa_pub_pem,
        PLATFORM_ARCHIVE_NAME,
        tmp.path(),
    )
    .await?;

    let extract_dir = tmp.path().join("extract");
    extract_and_replace_linux(
        &archive_path,
        &extract_dir,
        target.exe_path,
        target.assets_dir,
        target.icon_path,
    )?;

    Ok(InstalledUpdate {
        restart_target: RestartTarget::Installed(target.exe_path.to_path_buf()),
    })
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
pub(super) async fn install_update_into(
    release: &ReleaseInfo,
    target: &InstallTarget<'_>,
) -> Result<InstalledUpdate, String> {
    let app_parent = target
        .app_bundle
        .parent()
        .ok_or_else(|| format!("invalid app bundle path: {}", target.app_bundle.display()))?;
    ensure_dir_writable(app_parent).map_err(|error| {
        format!(
            "cannot update {}: {error}. Move Tape.app to a writable folder (such as Applications) or download the DMG manually.",
            target.app_bundle.display()
        )
    })?;

    let tmp = private_tempdir(".tape-update-", None)
        .map_err(|error| format!("failed to create temporary directory: {error}"))?;
    let (archive_path, _) = download_and_verify_archive(
        release,
        target.current_tag,
        target.current_commit,
        target.download_base,
        target.mldsa_pub_pem,
        PLATFORM_ARCHIVE_NAME,
        tmp.path(),
    )
    .await?;

    let mount_dir = tmp.path().join("mount");
    mount_and_replace_macos(&archive_path, &mount_dir, target.app_bundle)?;

    Ok(InstalledUpdate {
        restart_target: RestartTarget::Installed(target.app_bundle.to_path_buf()),
    })
}

fn verify_mldsa87(pub_pem: &str, message: &[u8], signature: &[u8]) -> Result<(), String> {
    let verifying_key = VerifyingKey::<MlDsa87>::from_public_key_pem(pub_pem)
        .map_err(|error| format!("invalid ML-DSA-87 public key: {error}"))?;
    let sig = Signature::<MlDsa87>::try_from(signature).map_err(|_| {
        "ML-DSA-87 signature verification failed: invalid signature encoding".to_owned()
    })?;
    if !verifying_key.verify_with_context(message, b"", &sig) {
        return Err("ML-DSA-87 signature verification failed".to_owned());
    }
    Ok(())
}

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

fn expected_sha512_from_manifest<'a>(
    manifest: &'a str,
    archive_name: &str,
) -> Result<&'a str, String> {
    manifest
        .lines()
        .find_map(|line| {
            let (hash, file) = line.split_once("  ")?;
            (file == archive_name).then_some(hash.trim())
        })
        .ok_or_else(|| format!("{archive_name} was not listed in SHA512SUMS"))
}

pub(super) fn verify_file_sha512(
    archive_path: &Path,
    expected: &str,
    archive_name: &str,
) -> Result<(), String> {
    let actual = file_sha512(archive_path)
        .map_err(|error| format!("failed hashing {archive_name}: {error}"))?;
    if !actual.eq_ignore_ascii_case(expected) {
        return Err(format!("SHA-512 checksum mismatch for {archive_name}"));
    }
    Ok(())
}

pub(super) fn file_sha512(path: &Path) -> io::Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = Sha512::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let read = file.read(&mut buf)?;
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

    Ok(actual)
}

pub(super) fn private_tempdir(
    prefix: &str,
    parent: Option<&Path>,
) -> io::Result<tempfile::TempDir> {
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;

    let mut builder = tempfile::Builder::new();
    builder.prefix(prefix);
    #[cfg(unix)]
    builder.permissions(fs::Permissions::from_mode(0o700));
    match parent {
        Some(dir) => builder.tempdir_in(dir),
        None => builder.tempdir(),
    }
}

pub(super) fn ensure_dir_writable(dir: &Path) -> io::Result<()> {
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;

    let mut builder = tempfile::Builder::new();
    builder.prefix(".tape-update-probe.");
    #[cfg(unix)]
    builder.permissions(fs::Permissions::from_mode(0o600));
    let probe = builder.tempfile_in(dir)?;
    drop(probe);
    Ok(())
}

/// Ensures every path component from `root` to `root/rel` exists and is not a symlink.
#[cfg(unix)]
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

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
struct MountedDmg {
    mount_dir: PathBuf,
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
impl MountedDmg {
    fn attach(dmg_path: &Path, mount_dir: &Path) -> Result<Self, String> {
        fs::create_dir_all(mount_dir)
            .map_err(|error| format!("failed creating DMG mount directory: {error}"))?;
        let output = Command::new("hdiutil")
            .args([
                "attach",
                "-nobrowse",
                "-readonly",
                "-noautoopen",
                "-noverify",
                "-mountpoint",
            ])
            .arg(mount_dir)
            .arg(dmg_path)
            .output()
            .map_err(|error| format!("failed to run hdiutil attach: {error}"))?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(format!("failed to mount release DMG: {}", stderr.trim()));
        }
        Ok(Self {
            mount_dir: mount_dir.to_path_buf(),
        })
    }

    fn path(&self) -> &Path {
        &self.mount_dir
    }
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
impl Drop for MountedDmg {
    fn drop(&mut self) {
        let detached = Command::new("hdiutil")
            .args(["detach", "-quiet"])
            .arg(&self.mount_dir)
            .status()
            .map(|status| status.success())
            .unwrap_or(false);
        if !detached {
            let _ = Command::new("hdiutil")
                .args(["detach", "-quiet", "-force"])
                .arg(&self.mount_dir)
                .status();
        }
    }
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
const MACOS_BUNDLE_ID: &str = "com.tape.desktop";

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
struct MacosCodeSignInfo {
    identifier: Option<String>,
    team_identifier: Option<String>,
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
fn read_macos_codesign_info(app_bundle: &Path) -> Result<MacosCodeSignInfo, String> {
    let output = Command::new("codesign")
        .args(["-dv"])
        .arg(app_bundle)
        .output()
        .map_err(|error| format!("failed to run codesign -dv: {error}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "failed reading macOS code signature details: {}",
            stderr.trim()
        ));
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    let mut identifier = None;
    let mut team_identifier = None;
    for line in stderr.lines() {
        if let Some(value) = line.strip_prefix("Identifier=") {
            identifier = Some(value.trim().to_owned());
        } else if let Some(value) = line.strip_prefix("TeamIdentifier=") {
            let trimmed = value.trim();
            if !trimmed.is_empty() && trimmed != "not set" {
                team_identifier = Some(trimmed.to_owned());
            }
        }
    }
    Ok(MacosCodeSignInfo {
        identifier,
        team_identifier,
    })
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
pub(super) fn verify_macos_codesign(
    app_bundle: &Path,
    expected_team_id: Option<&str>,
) -> Result<(), String> {
    let output = Command::new("codesign")
        .args(["--verify", "--deep", "--strict"])
        .arg(app_bundle)
        .output()
        .map_err(|error| format!("failed to run codesign: {error}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "macOS code signature verification failed: {}",
            stderr.trim()
        ));
    }
    let info = read_macos_codesign_info(app_bundle)?;
    if info.identifier.as_deref() != Some(MACOS_BUNDLE_ID) {
        return Err(format!(
            "macOS bundle identifier mismatch: expected '{MACOS_BUNDLE_ID}', found '{}'",
            info.identifier.as_deref().unwrap_or("<none>")
        ));
    }
    if let Some(expected_team) = expected_team_id
        && info.team_identifier.as_deref() != Some(expected_team)
    {
        return Err(format!(
            "macOS signing team mismatch: expected '{expected_team}', found '{}'",
            info.team_identifier.as_deref().unwrap_or("<none>")
        ));
    }
    Ok(())
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
fn atomic_swap_macos(new_path: &Path, existing_path: &Path) -> io::Result<()> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;

    let from = CString::new(new_path.as_os_str().as_bytes())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "path contains NUL byte"))?;
    let to = CString::new(existing_path.as_os_str().as_bytes())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "path contains NUL byte"))?;
    // SAFETY: `from` and `to` are valid NUL-terminated C strings passed to macOS
    // `renameatx_np` with `AT_FDCWD` and `RENAME_SWAP` to atomically exchange
    // both directory entries in a single kernel operation.
    let rc = unsafe {
        libc::renameatx_np(
            libc::AT_FDCWD,
            from.as_ptr(),
            libc::AT_FDCWD,
            to.as_ptr(),
            libc::RENAME_SWAP,
        )
    };
    if rc == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
fn mount_and_replace_macos(
    dmg_path: &Path,
    mount_dir: &Path,
    app_bundle: &Path,
) -> Result<(), String> {
    let app_parent = app_bundle
        .parent()
        .ok_or_else(|| format!("invalid app bundle path: {}", app_bundle.display()))?;
    let expected_team_id = if app_bundle.exists() {
        read_macos_codesign_info(app_bundle)?.team_identifier
    } else {
        None
    };

    // Private (0700), exclusively created randomized staging directory on the
    // destination filesystem so no predictable path is ever created or removed,
    // and Drop cleans up either the unused staged bundle or the swapped-out old bundle.
    let stage_dir = private_tempdir(".tape-update-", Some(app_parent))
        .map_err(|error| format!("failed creating staging directory: {error}"))?;
    let stage_app = stage_dir.path().join("Tape.app");

    {
        let mounted = MountedDmg::attach(dmg_path, mount_dir)?;
        let mounted_app = verify_no_symlinks(mounted.path(), Path::new("Tape.app"), false)?;
        let _ = verify_no_symlinks(&mounted_app, Path::new("Contents/MacOS/tape"), true)?;
        verify_macos_codesign(&mounted_app, expected_team_id.as_deref())?;

        // Stage the entire .app bundle onto the destination filesystem using ditto
        // so bundle permissions, symlinks and code-signing metadata stay intact.
        let output = Command::new("ditto")
            .arg(&mounted_app)
            .arg(&stage_app)
            .output()
            .map_err(|error| format!("failed to run ditto: {error}"))?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(format!(
                "failed staging updated Tape.app: {}",
                stderr.trim()
            ));
        }
    }

    verify_macos_codesign(&stage_app, expected_team_id.as_deref())?;

    // Atomically exchange the installed bundle with the staged replacement in a
    // single kernel operation; `stage_dir`'s Drop removes the swapped-out old app.
    if app_bundle.exists() {
        atomic_swap_macos(&stage_app, app_bundle).map_err(|error| {
            format!(
                "failed atomically replacing {}: {error}",
                app_bundle.display()
            )
        })?;
    } else {
        fs::rename(&stage_app, app_bundle).map_err(|error| {
            format!(
                "failed installing updated {}: {error}",
                app_bundle.display()
            )
        })?;
    }

    // Best-effort LaunchServices & mtime refresh so Finder/Dock pick up the new version and icon.
    let _ = Command::new("touch").arg(app_bundle).status();
    let lsregister = "/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister";
    let _ = Command::new(lsregister)
        .args(["-f", "-R"])
        .arg(app_bundle)
        .status();

    Ok(())
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn extract_and_replace_linux(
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

    let exe_dir = exe_path
        .parent()
        .ok_or_else(|| format!("invalid executable path: {}", exe_path.display()))?;
    let assets_parent = assets_dir
        .parent()
        .ok_or_else(|| format!("invalid assets directory: {}", assets_dir.display()))?;
    fs::create_dir_all(assets_parent)
        .map_err(|error| format!("failed creating {}: {error}", assets_parent.display()))?;

    // 1. Stage BOTH binary and assets in private (0700) randomized directories
    //    on their destination filesystems before touching the live installation.
    let bin_stage_dir = private_tempdir(".tape-update-bin-", Some(exe_dir))
        .map_err(|error| format!("failed creating binary staging directory: {error}"))?;
    let stage_bin = bin_stage_dir.path().join("tape");
    copy_and_sync(&extracted_bin, &stage_bin, 0o755)
        .map_err(|error| format!("failed staging updated binary: {error}"))?;

    let backup_bin = bin_stage_dir.path().join("tape.old");
    let had_existing_bin = exe_path.exists();
    if had_existing_bin {
        fs::hard_link(exe_path, &backup_bin).map_err(|error| {
            format!(
                "failed backing up existing {}: {error}",
                exe_path.display()
            )
        })?;
    }

    let assets_stage_dir = private_tempdir(".tape-update-assets-", Some(assets_parent))
        .map_err(|error| format!("failed creating assets staging directory: {error}"))?;
    let stage_assets = assets_stage_dir.path().join("new");
    let backup_assets = assets_stage_dir.path().join("old");
    copy_dir_recursive(&extracted_assets, &stage_assets)
        .map_err(|error| format!("failed staging updated assets: {error}"))?;

    // 2. Swap binary and assets back to back with atomic same-filesystem renames,
    //    rolling back the binary as well if installing assets fails (preserving
    //    backups on disk if rollback itself fails).
    fs::rename(&stage_bin, exe_path)
        .map_err(|error| format!("failed replacing {}: {error}", exe_path.display()))?;

    let had_existing_assets = assets_dir.exists();
    if had_existing_assets && let Err(error) = fs::rename(assets_dir, &backup_assets) {
        if had_existing_bin && let Err(restore_err) = fs::rename(&backup_bin, exe_path) {
            let kept = bin_stage_dir.keep();
            return Err(format!(
                "failed backing up existing assets ({error}) and failed restoring binary ({restore_err}); backup preserved in {}",
                kept.display()
            ));
        }
        return Err(format!("failed backing up existing assets: {error}"));
    }
    if let Err(error) = fs::rename(&stage_assets, assets_dir) {
        let mut rollback_notes = Vec::new();
        if had_existing_assets && let Err(restore_err) = fs::rename(&backup_assets, assets_dir) {
            let kept = assets_stage_dir.keep();
            rollback_notes.push(format!(
                "failed restoring assets ({restore_err}; backup preserved in {})",
                kept.display()
            ));
        }
        if had_existing_bin && let Err(restore_err) = fs::rename(&backup_bin, exe_path) {
            let kept = bin_stage_dir.keep();
            rollback_notes.push(format!(
                "failed restoring binary ({restore_err}; backup preserved in {})",
                kept.display()
            ));
        }
        if rollback_notes.is_empty() {
            return Err(format!(
                "failed installing assets into {}: {error}",
                assets_dir.display()
            ));
        }
        return Err(format!(
            "failed installing assets into {} ({error}); {}",
            assets_dir.display(),
            rollback_notes.join("; ")
        ));
    }

    // 3. Atomically refresh the installed hicolor icon if present (never writing through symlinks).
    if let Some(icon_dest) = icon_path
        && let Ok(meta) = fs::symlink_metadata(icon_dest)
        && meta.is_file()
        && let Some(icon_dir) = icon_dest.parent()
        && let Ok(icon_stage_dir) = private_tempdir(".tape-icon-", Some(icon_dir))
    {
        let stage_icon = icon_stage_dir.path().join("tape.svg");
        if copy_and_sync(&extracted_icon, &stage_icon, 0o644).is_ok() {
            let _ = fs::rename(&stage_icon, icon_dest);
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
