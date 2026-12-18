//! Stages a signed release and applies it in a separate process after Tape exits.

use std::ffi::{OsStr, OsString};
use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::{FromRawHandle, OwnedHandle};
use std::path::{Component, Path};
use std::process::Command;
use std::sync::OnceLock;
use std::time::Duration;

use windows::Win32::{
    Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_INVALID_PARAMETER, WAIT_OBJECT_0},
    Storage::{
        FileSystem::{
            FILE_ATTRIBUTE_REPARSE_POINT, FILE_SHARE_READ, MOVEFILE_REPLACE_EXISTING,
            MOVEFILE_WRITE_THROUGH, MoveFileExW,
        },
        Packaging::Appx::GetCurrentPackageFullName,
    },
    System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject},
};
use windows::core::{HSTRING, PCWSTR};

use super::install::{
    RELEASE_SIGNING_PUB, download_and_verify_archive, download_base_url, ensure_dir_writable,
    file_sha512, private_tempdir, verify_file_sha512,
};
use super::{
    CURRENT_COMMIT_SHA, CURRENT_RELEASE_TAG, InstalledUpdate, PLATFORM_ARCHIVE_NAME, ReleaseInfo,
    RestartTarget,
};

const APPLY_UPDATE: &str = "--tape-apply-staged-update";
const STAGE_PREFIX: &str = ".tape-update-";
const FINISHED: &str = "finished";
const REPLACEMENT: &str = "replacement.exe";

#[derive(Debug)]
pub(crate) struct PreparedUpdate {
    stage: tempfile::TempDir,
    target_name: OsString,
    installed_hash: String,
    download_hash: String,
}

/// Whether Tape runs from its Microsoft Store package (ci/windows.ps1), which
/// the Store updates and Windows keeps read-only.
pub(crate) fn store_managed() -> bool {
    static PACKAGED: OnceLock<bool> = OnceLock::new();
    *PACKAGED.get_or_init(|| {
        let mut length = 0;
        // SAFETY: a zero length with no buffer only asks for the name's size.
        let result = unsafe { GetCurrentPackageFullName(&mut length, None) };
        result == ERROR_INSUFFICIENT_BUFFER
    })
}

pub(super) fn prepare(release: ReleaseInfo) -> Result<InstalledUpdate, String> {
    if CURRENT_RELEASE_TAG.is_empty() {
        return Err("Development builds cannot self-update.".into());
    }

    let exe = std::env::current_exe()
        .map_err(|error| format!("could not locate the installed executable: {error}"))?;
    let exe_dir = exe
        .parent()
        .ok_or("could not locate the installation folder")?;
    let target_name = exe
        .file_name()
        .ok_or("could not name the installed executable")?;
    check_plain_path(&exe, false).map_err(|error| format!("invalid installation: {error}"))?;
    ensure_dir_writable(exe_dir)
        .map_err(|error| format!("cannot update {}: {error}", exe.display()))?;
    let installed_hash = file_sha512(&exe)
        .map_err(|error| format!("could not hash the installed executable: {error}"))?;

    // Keep the staging area on the same volume as the installed executable.
    let stage = private_tempdir(STAGE_PREFIX, Some(exe_dir))
        .map_err(|error| format!("failed to create the update staging folder: {error}"))?;
    let (_, download_hash) = crate::http::block_on(download_and_verify_archive(
        &release,
        CURRENT_RELEASE_TAG,
        CURRENT_COMMIT_SHA,
        &download_base_url(),
        RELEASE_SIGNING_PUB,
        PLATFORM_ARCHIVE_NAME,
        stage.path(),
    ))?;

    Ok(InstalledUpdate {
        restart_target: RestartTarget::Staged(PreparedUpdate {
            stage,
            target_name: target_name.to_owned(),
            installed_hash,
            download_hash,
        }),
    })
}

impl PreparedUpdate {
    pub(super) fn start(self, restart: bool) -> Result<(), String> {
        let helper = self.stage.path().join(PLATFORM_ARCHIVE_NAME);
        // Keep the verified image open without sharing writes or deletion until
        // CreateProcess has opened it as an executable image.
        let _verified_image = OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ.0)
            .open(&helper)
            .map_err(|error| format!("could not open the staged update: {error}"))?;
        verify_file_sha512(&helper, &self.download_hash, PLATFORM_ARCHIVE_NAME)?;

        Command::new(&helper)
            .arg(APPLY_UPDATE)
            .arg(std::process::id().to_string())
            .arg(&self.target_name)
            .arg(&self.installed_hash)
            .arg(&self.download_hash)
            .arg(if restart { "restart" } else { "quit" })
            .args(std::env::args_os().skip(1))
            .spawn()
            .map_err(|error| format!("could not start the Windows updater: {error}"))?;
        let _ = self.stage.keep();
        Ok(())
    }
}

/// Runs the update helper before opening any Tape services. Regular launches
/// remove completed staging folders in the background.
pub fn handle_startup() -> Result<bool, String> {
    let mut args = std::env::args_os().skip(1);
    if args.next().as_deref() != Some(OsStr::new(APPLY_UPDATE)) {
        std::thread::spawn(clean_finished_updates);
        return Ok(false);
    }

    let parent_pid = args
        .next()
        .and_then(|pid| pid.to_str()?.parse::<u32>().ok())
        .filter(|&pid| pid != 0 && pid != std::process::id())
        .ok_or("invalid update parent process")?;
    let target_name = args.next().ok_or("missing update destination")?;
    let installed_hash = args
        .next()
        .and_then(|hash| hash.into_string().ok())
        .ok_or("missing installed checksum")?;
    let download_hash = args
        .next()
        .and_then(|hash| hash.into_string().ok())
        .ok_or("missing downloaded checksum")?;
    let restart = match args.next().as_deref().and_then(OsStr::to_str) {
        Some("restart") => true,
        Some("quit") => false,
        _ => return Err("invalid update restart mode".into()),
    };

    let helper = std::env::current_exe().map_err(|error| error.to_string())?;
    let stage = helper
        .parent()
        .filter(|path| is_stage(path))
        .ok_or("invalid update staging folder")?;
    if helper.file_name() != Some(OsStr::new(PLATFORM_ARCHIVE_NAME))
        || !matches!(
            Path::new(&target_name)
                .components()
                .collect::<Vec<_>>()
                .as_slice(),
            [Component::Normal(_)]
        )
        || !Path::new(&target_name)
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
    {
        return Err("invalid update executable path".into());
    }
    let exe_dir = stage
        .parent()
        .ok_or("could not locate the update destination")?;
    let target = exe_dir.join(target_name);

    let result = wait_for_exit(parent_pid)
        .and_then(|()| replace_executable(&helper, &target, &installed_hash, &download_hash));
    if let Err(error) = fs::write(
        stage.join(FINISHED),
        result.as_ref().err().map_or("", String::as_str),
    ) {
        log::warn!("could not record Windows update result: {error}");
    }

    result?;
    if restart {
        Command::new(&target)
            .args(args)
            .spawn()
            .map_err(|error| format!("could not restart Tape: {error}"))?;
    }
    Ok(true)
}

fn wait_for_exit(pid: u32) -> Result<(), String> {
    // SAFETY: OpenProcess returns a new process handle. It can only be waited on.
    let handle = match unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid) } {
        Ok(handle) => handle,
        Err(error) if error.code() == ERROR_INVALID_PARAMETER.to_hresult() => return Ok(()),
        Err(error) => return Err(format!("could not wait for Tape to close: {error}")),
    };
    // SAFETY: ownership of the handle returned by OpenProcess is transferred here.
    let _owned_handle = unsafe { OwnedHandle::from_raw_handle(handle.0) };
    // SAFETY: the owned process handle remains open until the wait finishes.
    if unsafe { WaitForSingleObject(handle, 30_000) } == WAIT_OBJECT_0 {
        Ok(())
    } else {
        Err("Tape did not exit before the update deadline".into())
    }
}

pub(super) fn replace_executable(
    helper: &Path,
    target: &Path,
    installed_hash: &str,
    download_hash: &str,
) -> Result<(), String> {
    let stage = helper.parent().ok_or("missing update staging folder")?;
    check_plain_path(stage, true).map_err(|error| error.to_string())?;
    check_plain_path(target, false).map_err(|error| error.to_string())?;
    let lock_path = target.with_file_name(".tape-update.lock");
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(lock_path)
        .map_err(|error| format!("could not open the update lock: {error}"))?;
    lock.try_lock()
        .map_err(|error| format!("could not acquire the update lock: {error}"))?;
    // A mapped executable cannot be moved on Windows. Copy the running helper
    // to a new file, verify the copy, and close it before the rename.
    let replacement = stage.join(REPLACEMENT);
    let mut source = File::open(helper).map_err(|error| error.to_string())?;
    let mut destination = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&replacement)
        .map_err(|error| error.to_string())?;
    io::copy(&mut source, &mut destination)
        .and_then(|_| destination.sync_all())
        .map_err(|error| format!("could not stage the replacement executable: {error}"))?;
    drop(destination);
    verify_file_sha512(&replacement, download_hash, PLATFORM_ARCHIVE_NAME)?;
    verify_file_sha512(target, installed_hash, "the installed Tape executable")?;

    let source = HSTRING::from(replacement.as_os_str());
    let destination = HSTRING::from(target.as_os_str());
    // SAFETY: both paths are NUL-terminated and live through the call. The
    // replacement is on the target volume. COPY_ALLOWED is deliberately absent.
    unsafe {
        MoveFileExW(
            PCWSTR(source.as_ptr()),
            PCWSTR(destination.as_ptr()),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    }
    .map_err(|error| format!("could not replace {}: {error}", target.display()))
}

fn is_stage(path: &Path) -> bool {
    path.file_name()
        .and_then(OsStr::to_str)
        .is_some_and(|name| name.starts_with(STAGE_PREFIX))
        && check_plain_path(path, true).is_ok()
}

fn check_plain_path(path: &Path, is_dir: bool) -> io::Result<()> {
    let meta = fs::symlink_metadata(path)?;
    if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0
        || if is_dir {
            !meta.is_dir()
        } else {
            !meta.is_file()
        }
    {
        return Err(io::Error::other(format!(
            "unexpected file type at {}",
            path.display()
        )));
    }
    Ok(())
}

fn clean_finished_updates() {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let Some(entries) = exe.parent().and_then(|dir| fs::read_dir(dir).ok()) else {
        return;
    };
    for entry in entries.flatten() {
        let stage = entry.path();
        let finished = stage.join(FINISHED);
        if !is_stage(&stage) || check_plain_path(&finished, false).is_err() {
            continue;
        }
        if let Ok(message) = fs::read_to_string(&finished)
            && !message.is_empty()
        {
            log::warn!("Windows update failed: {message}");
        }
        for attempt in 0..10 {
            match fs::remove_file(stage.join(PLATFORM_ARCHIVE_NAME)) {
                Ok(()) => break,
                Err(error) if error.kind() == io::ErrorKind::NotFound => break,
                Err(_) if attempt < 9 => std::thread::sleep(Duration::from_millis(100)),
                Err(_) => break,
            }
        }
        if stage.join(PLATFORM_ARCHIVE_NAME).exists() {
            continue;
        }
        for name in [REPLACEMENT, "SHA512SUMS", "SHA512SUMS.sig", FINISHED] {
            let _ = fs::remove_file(stage.join(name));
        }
        let _ = fs::remove_dir(&stage);
    }
}
