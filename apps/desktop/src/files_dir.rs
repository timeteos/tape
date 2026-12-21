//! Desktop blob-files folder resolution, pointer persistence, and startup relocation.
//!
//! Tape's databases (`device.db`, `libraries/`) stay in the app data folder.
//! Only the blob directories (`audio/`, `artwork/`) live in the configurable
//! files folder (by default `<data_dir>/files`). Changing the folder writes a
//! pending move marker (`files-dir.move`) and restarts Tape so relocation runs
//! at startup before any database, download, or player opens.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// Blob directories inside the files folder.
const BLOB_DIRS: &[&str] = &["audio", "artwork"];

/// Active blob-files folder configuration for this desktop process.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilesDirConfig {
    /// The active blobs folder for this session (`TapeAppConfig::files_path`).
    pub current: PathBuf,
    /// The default blobs folder (`<db_dir>/files`).
    pub default: PathBuf,
    /// Folder holding `device.db`, `files-dir`, and `files-dir.move`.
    db_dir: PathBuf,
    /// True when `--db` was passed (restarting via GPUI would drop `--db`).
    pub overridden_by_cli: bool,
    /// Error or cleanup warning from a startup relocation attempt.
    pub error: Option<String>,
}

impl FilesDirConfig {
    pub fn is_default(&self) -> bool {
        normalize_path(&self.current) == normalize_path(&self.default)
    }

    /// Validate `target` and record it in `files-dir.move` for the next launch.
    pub fn schedule_move(&self, target: &Path) -> Result<(), String> {
        validate_target(&self.current, target)?;
        write_path_file(&self.db_dir.join("files-dir.move"), target)
    }
}

/// Resolve the blob-files folder at desktop startup, running any pending move
/// recorded by the previous session before `TapeApp` opens any database.
pub fn resolve(db_path: &Path, overridden_by_cli: bool) -> FilesDirConfig {
    let db_dir = db_path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .map(Path::to_owned)
        .unwrap_or_else(|| PathBuf::from("."));
    let default = db_dir.join("files");
    if overridden_by_cli {
        return FilesDirConfig {
            current: default.clone(),
            default,
            db_dir,
            overridden_by_cli: true,
            error: None,
        };
    }

    let pointer = db_dir.join("files-dir");
    let marker = db_dir.join("files-dir.move");
    let mut current = read_path_file(&pointer).unwrap_or_else(|| default.clone());
    let mut error = None;

    if let Some(target) = read_path_file(&marker) {
        match move_blobs(&current, &target, &pointer, &default) {
            Ok(warning) => {
                current = target;
                error = warning;
            }
            Err(err) => error = Some(err),
        }
        let _ = fs::remove_file(&marker);
    }

    FilesDirConfig {
        current,
        default,
        db_dir,
        overridden_by_cli: false,
        error,
    }
}

/// Validate moving blob files from `current` to `target`.
pub fn validate_target(current: &Path, target: &Path) -> Result<(), String> {
    if !target.is_absolute() {
        return Err("Choose an absolute folder path.".to_owned());
    }
    if target
        .to_str()
        .is_none_or(|text| text.contains(['\n', '\r']))
    {
        return Err("Choose a valid UTF-8 folder path without line breaks.".to_owned());
    }
    match fs::symlink_metadata(target) {
        Ok(_) => {
            let meta = fs::metadata(target)
                .map_err(|error| format!("Cannot access the selected folder: {error}"))?;
            if !meta.is_dir() {
                return Err("The selected path is not a folder.".to_owned());
            }
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(format!("Cannot access the selected folder: {error}")),
    }
    let current_norm = normalize_path(current);
    let target_norm = normalize_path(target);
    if current_norm == target_norm {
        return Err("Tape already stores files in this folder.".to_owned());
    }
    if target_norm.starts_with(&current_norm) {
        return Err("Choose a folder outside the current files folder.".to_owned());
    }
    if current_norm.starts_with(&target_norm) {
        return Err("Choose a folder that does not contain the current files folder.".to_owned());
    }
    for dir in BLOB_DIRS {
        let existing = target.join(dir);
        match fs::symlink_metadata(&existing) {
            Ok(_) => {
                return Err(format!(
                    "The selected folder already contains '{dir}'. Choose another folder."
                ));
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(format!("Cannot inspect {}: {error}", existing.display())),
        }
    }
    Ok(())
}

/// Stage `audio/` and `artwork/` into `to` (hard-linking on the same filesystem
/// with exclusive copy fallback across devices), commit `pointer` atomically,
/// then remove the old blob directories from `from`.
fn move_blobs(
    from: &Path,
    to: &Path,
    pointer: &Path,
    default: &Path,
) -> Result<Option<String>, String> {
    validate_target(from, to)?;
    fs::create_dir_all(to)
        .map_err(|error| format!("Cannot create target folder ({}): {error}", to.display()))?;

    let mut present = Vec::new();
    for &dir in BLOB_DIRS {
        let path = from.join(dir);
        match fs::symlink_metadata(&path) {
            Ok(meta) if !meta.file_type().is_symlink() && meta.is_dir() => present.push(dir),
            Ok(_) => {
                return Err(format!(
                    "Cannot move {}: expected a folder.",
                    path.display()
                ));
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(format!("Cannot inspect {}: {error}", path.display())),
        }
    }

    let mut created = Vec::new();
    for &dir in &present {
        let src = from.join(dir);
        let dst = to.join(dir);
        let result = fs::create_dir(&dst).and_then(|()| {
            created.push(dir);
            populate_dir(&src, &dst)
        });
        if let Err(error) = result {
            for name in &created {
                let _ = fs::remove_dir_all(to.join(name));
            }
            return Err(format!("Cannot move {}: {error}", src.display()));
        }
    }

    if let Err(error) = save_pointer(pointer, to, default) {
        for name in &created {
            let _ = fs::remove_dir_all(to.join(name));
        }
        return Err(error);
    }

    let mut cleanup_failed = false;
    for &dir in &present {
        let old = from.join(dir);
        if let Err(error) = fs::remove_dir_all(&old)
            && error.kind() != io::ErrorKind::NotFound
        {
            log::warn!("cannot remove {}: {error}", old.display());
            cleanup_failed = true;
        }
    }
    Ok(cleanup_failed.then(|| {
        format!(
            "Files moved, but some old files could not be removed from {}.",
            from.display()
        )
    }))
}

fn populate_dir(src: &Path, dst: &Path) -> io::Result<()> {
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        let from = entry.path();
        let to = dst.join(entry.file_name());
        if kind.is_dir() {
            fs::create_dir(&to)?;
            populate_dir(&from, &to)?;
        } else if kind.is_file() {
            match fs::hard_link(&from, &to) {
                Ok(()) => {}
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::CrossesDevices
                            | io::ErrorKind::Unsupported
                            | io::ErrorKind::PermissionDenied
                    ) =>
                {
                    let mut src_file = File::open(&from)?;
                    let mut dst_file = OpenOptions::new().write(true).create_new(true).open(&to)?;
                    io::copy(&mut src_file, &mut dst_file)?;
                    let _ = dst_file.set_permissions(src_file.metadata()?.permissions());
                }
                Err(error) => return Err(error),
            }
        } else {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                format!("unsupported entry: {}", from.display()),
            ));
        }
    }
    Ok(())
}

fn read_path_file(path: &Path) -> Option<PathBuf> {
    let text = fs::read_to_string(path).ok()?;
    let line = text.trim_end_matches('\n');
    let path = PathBuf::from(line);
    (!line.is_empty() && path.is_absolute()).then_some(path)
}

fn save_pointer(pointer: &Path, target: &Path, default: &Path) -> Result<(), String> {
    if normalize_path(target) == normalize_path(default) {
        return match fs::remove_file(pointer) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(format!("Cannot reset files folder setting: {error}")),
        };
    }
    write_path_file(pointer, target)
}

fn write_path_file(path: &Path, value: &Path) -> Result<(), String> {
    let text = value
        .to_str()
        .filter(|text| !text.contains(['\n', '\r']))
        .ok_or_else(|| "The selected folder path cannot be saved.".to_owned())?;
    let parent = path
        .parent()
        .ok_or_else(|| "Cannot save files folder setting: missing parent folder.".to_owned())?;
    fs::create_dir_all(parent).map_err(|error| {
        format!(
            "Cannot create settings folder ({}): {error}",
            parent.display()
        )
    })?;

    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let pid = std::process::id();
    let (tmp_path, mut tmp_file) = (0..128)
        .find_map(|_| {
            let n = COUNTER.fetch_add(1, Ordering::Relaxed);
            let candidate = parent.join(format!(".files-dir.{pid}.{n}.tmp"));
            match OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&candidate)
            {
                Ok(file) => Some(Ok((candidate, file))),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => None,
                Err(error) => Some(Err(format!("Cannot save files folder setting: {error}"))),
            }
        })
        .transpose()?
        .ok_or_else(|| "Cannot allocate temporary file for files folder setting.".to_owned())?;

    let write = tmp_file
        .write_all(text.as_bytes())
        .and_then(|()| tmp_file.write_all(b"\n"))
        .and_then(|()| tmp_file.sync_all());
    drop(tmp_file);
    if let Err(error) = write {
        let _ = fs::remove_file(&tmp_path);
        return Err(format!("Cannot save files folder setting: {error}"));
    }
    fs::rename(&tmp_path, path).map_err(|error| {
        let _ = fs::remove_file(&tmp_path);
        format!("Cannot save files folder setting: {error}")
    })
}

fn normalize_path(path: &Path) -> PathBuf {
    let mut existing = path.to_path_buf();
    let mut tail = Vec::new();
    while !existing.exists() {
        let Some(name) = existing.file_name() else {
            break;
        };
        tail.push(name.to_os_string());
        if !existing.pop() {
            break;
        }
    }
    let mut base = fs::canonicalize(&existing).unwrap_or(existing);
    for part in tail.into_iter().rev() {
        base.push(part);
    }
    let mut out = PathBuf::new();
    for component in base.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TempDir(PathBuf);
    impl TempDir {
        fn new() -> Self {
            static N: AtomicU64 = AtomicU64::new(0);
            let path = std::env::temp_dir().join(format!(
                "tape-files-dir-{}-{}",
                std::process::id(),
                N.fetch_add(1, Ordering::Relaxed)
            ));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn startup_move_relocates_only_blobs_and_resets() {
        let dir = TempDir::new();
        let db_path = dir.0.join("app/device.db");
        let default = dir.0.join("app/files");
        #[cfg(not(target_os = "windows"))]
        let custom = dir.0.join("Music ");
        // Win32 normalizes trailing spaces in ordinary folder names.
        #[cfg(target_os = "windows")]
        let custom = dir.0.join("My Music");
        fs::create_dir_all(default.join("audio/ab")).unwrap();
        fs::create_dir_all(default.join("artwork/original/cd")).unwrap();
        fs::write(&db_path, b"db").unwrap();
        fs::write(default.join("audio/ab/track.flac"), b"audio").unwrap();
        fs::write(default.join("artwork/original/cd/cover.jpg"), b"cover").unwrap();
        fs::write(default.join("unrelated.txt"), b"keep").unwrap();

        let initial = resolve(&db_path, false);
        assert_eq!(initial.current, default);
        assert!(initial.is_default());
        assert_eq!(initial.error, None);

        initial.schedule_move(&custom).unwrap();
        let moved = resolve(&db_path, false);
        assert_eq!(moved.current, custom);
        assert!(!moved.is_default());
        assert_eq!(moved.error, None);
        assert_eq!(
            fs::read(custom.join("audio/ab/track.flac")).unwrap(),
            b"audio"
        );
        assert_eq!(
            fs::read(custom.join("artwork/original/cd/cover.jpg")).unwrap(),
            b"cover"
        );
        assert_eq!(fs::read(&db_path).unwrap(), b"db");
        assert_eq!(fs::read(default.join("unrelated.txt")).unwrap(), b"keep");
        assert!(!default.join("audio").exists());
        assert!(!default.join("artwork").exists());

        // Subsequent launch keeps the custom folder.
        let reopened = resolve(&db_path, false);
        assert_eq!(reopened.current, custom);

        // Reset moves blobs back to default and removes the pointer file.
        reopened.schedule_move(&default).unwrap();
        let reset = resolve(&db_path, false);
        assert_eq!(reset.current, default);
        assert!(reset.is_default());
        assert!(!dir.0.join("app/files-dir").exists());
        assert_eq!(
            fs::read(default.join("audio/ab/track.flac")).unwrap(),
            b"audio"
        );
    }

    #[test]
    fn validation_and_failed_move_leave_existing_files_untouched() {
        let dir = TempDir::new();
        let db_path = dir.0.join("app/device.db");
        let default = dir.0.join("app/files");
        let target = dir.0.join("target");
        fs::create_dir_all(default.join("audio/ab")).unwrap();
        fs::write(default.join("audio/ab/track.flac"), b"audio").unwrap();
        fs::create_dir_all(&target).unwrap();

        assert!(validate_target(&default, &default).is_err());
        assert!(validate_target(&default, &default.join("sub")).is_err());
        assert!(validate_target(&default.join("sub"), &default).is_err());

        // Destination gains a conflicting `audio/` after scheduling: move fails safely.
        let config = resolve(&db_path, false);
        config.schedule_move(&target).unwrap();
        fs::create_dir_all(target.join("audio")).unwrap();
        fs::write(target.join("audio/precious.flac"), b"keep").unwrap();

        let after = resolve(&db_path, false);
        assert_eq!(after.current, default);
        assert!(after.error.is_some());
        assert_eq!(
            fs::read(target.join("audio/precious.flac")).unwrap(),
            b"keep"
        );
        assert_eq!(
            fs::read(default.join("audio/ab/track.flac")).unwrap(),
            b"audio"
        );
        // Marker was cleared so the next launch starts cleanly without retrying.
        assert_eq!(resolve(&db_path, false).error, None);
    }
}
