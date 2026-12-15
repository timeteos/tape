//! Embeds build settings at compile time: release metadata
//! (`TAPE_RELEASE_TAG`, `TAPE_COMMIT_SHA`), so the desktop updater knows which
//! release this binary came from, and whether it sends the startup telemetry
//! ping (`TAPE_SEND_TELEMETRY` set and not empty: the `tape_send_telemetry` cfg).

use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-env-changed=TAPE_RELEASE_TAG");
    println!("cargo:rerun-if-env-changed=TAPE_COMMIT_SHA");
    println!("cargo:rerun-if-env-changed=TAPE_SEND_TELEMETRY");
    println!("cargo:rustc-check-cfg=cfg(tape_send_telemetry)");

    let release_tag = std::env::var("TAPE_RELEASE_TAG").unwrap_or_default();
    let commit_sha = std::env::var("TAPE_COMMIT_SHA")
        .ok()
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
        .or_else(git_commit_sha)
        .unwrap_or_default();

    println!("cargo:rustc-env=TAPE_RELEASE_TAG={}", release_tag.trim());
    println!("cargo:rustc-env=TAPE_COMMIT_SHA={commit_sha}");

    if std::env::var("TAPE_SEND_TELEMETRY").is_ok_and(|value| !value.trim().is_empty()) {
        println!("cargo:rustc-cfg=tape_send_telemetry");
    }
}

fn git_commit_sha() -> Option<String> {
    if let Some(head_path) = git_path("HEAD") {
        println!("cargo:rerun-if-changed={}", head_path.display());
        if let Ok(head_contents) = fs::read_to_string(&head_path)
            && let Some(reference) = head_contents.trim().strip_prefix("ref: ")
        {
            if let Some(ref_path) = git_path(reference) {
                println!("cargo:rerun-if-changed={}", ref_path.display());
            }
            if let Some(packed_refs) = git_path("packed-refs") {
                println!("cargo:rerun-if-changed={}", packed_refs.display());
            }
        }
    }

    let output = Command::new("git")
        .args(["rev-parse", "HEAD"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let sha = String::from_utf8(output.stdout).ok()?;
    let sha = sha.trim();
    (!sha.is_empty()).then(|| sha.to_owned())
}

fn git_path(path: &str) -> Option<PathBuf> {
    let output = Command::new("git")
        .args(["rev-parse", "--git-path", path])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let resolved = String::from_utf8(output.stdout).ok()?;
    let resolved = resolved.trim();
    (!resolved.is_empty()).then(|| PathBuf::from(resolved))
}
