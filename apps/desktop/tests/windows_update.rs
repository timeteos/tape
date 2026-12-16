#![cfg(all(target_os = "windows", target_arch = "x86_64"))]

use std::fs::{self, OpenOptions};
use std::os::windows::{fs::OpenOptionsExt, process::CommandExt};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

use sha2::{Digest, Sha512};

#[test]
fn updater_waits_for_tape_and_restarts_the_atomic_replacement() {
    let install = tempfile::tempdir().unwrap();
    let stage = tempfile::Builder::new()
        .prefix(".tape-update-")
        .tempdir_in(install.path())
        .unwrap();
    let installed = install.path().join("Tape Player.exe");
    let old = b"old Tape executable";
    fs::write(&installed, old).unwrap();
    let library = install.path().join("device.db");
    fs::write(&library, b"existing library").unwrap();

    let helper = stage.path().join("tape-windows-x86_64.exe");
    fs::copy(env!("CARGO_BIN_EXE_tape"), &helper).unwrap();
    let new_hash = format!("{:x}", Sha512::digest(fs::read(&helper).unwrap()));
    let old_hash = format!("{:x}", Sha512::digest(old));

    // A real process stands in for Tape while it drains its library on quit.
    let powershell = Path::new(&std::env::var_os("SystemRoot").unwrap())
        .join("System32/WindowsPowerShell/v1.0/powershell.exe");
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let close_signal = install.path().join("parent-may-exit");
    let mut closing = Command::new(powershell)
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            concat!(
                "$until = (Get-Date).AddSeconds(45); ",
                "while (!(Test-Path -LiteralPath $env:TAPE_TEST_CLOSE_SIGNAL)) { ",
                "if ((Get-Date) -ge $until) { exit 1 }; Start-Sleep -Milliseconds 50 }",
            ),
        ])
        .env("TAPE_TEST_CLOSE_SIGNAL", &close_signal)
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .unwrap();

    let verified_image = OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(&helper)
        .unwrap();
    let mut updater = Command::new(&helper)
        .arg("--tape-apply-staged-update")
        .arg(closing.id().to_string())
        .arg(installed.file_name().unwrap())
        .args([&old_hash, &new_hash, "restart", "--version"])
        .creation_flags(CREATE_NO_WINDOW)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    drop(verified_image);
    std::thread::sleep(Duration::from_millis(200));
    let early_parent_exit = closing.try_wait().unwrap();
    let early_updater_exit = updater.try_wait().unwrap();
    let installed_before_close = fs::read(&installed).unwrap();
    fs::write(&close_signal, b"").unwrap();

    assert!(closing.wait().unwrap().success());
    let result = updater.wait_with_output().unwrap();
    assert!(early_parent_exit.is_none());
    assert!(
        early_updater_exit.is_none(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(installed_before_close, old);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(String::from_utf8_lossy(&result.stdout).starts_with("tape "));
    assert_eq!(
        format!("{:x}", Sha512::digest(fs::read(&installed).unwrap())),
        new_hash
    );
    assert_eq!(fs::read(&library).unwrap(), b"existing library");
}
