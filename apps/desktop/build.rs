//! Embeds release metadata (`TAPE_RELEASE_TAG`, `TAPE_COMMIT_SHA`) at compile
//! time so the desktop updater knows which release this binary came from.
//! Also embeds the Windows shell icon in the executable.

use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-env-changed=TAPE_RELEASE_TAG");
    println!("cargo:rerun-if-env-changed=TAPE_COMMIT_SHA");

    let release_tag = std::env::var("TAPE_RELEASE_TAG").unwrap_or_default();
    let commit_sha = std::env::var("TAPE_COMMIT_SHA")
        .ok()
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
        .or_else(git_commit_sha)
        .unwrap_or_default();

    println!("cargo:rustc-env=TAPE_RELEASE_TAG={}", release_tag.trim());
    println!("cargo:rustc-env=TAPE_COMMIT_SHA={commit_sha}");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_windows_icon();
    }
}

fn embed_windows_icon() {
    const SIZES: [u16; 5] = [16, 24, 32, 48, 256];
    let out_dir = PathBuf::from(std::env::var_os("OUT_DIR").expect("Cargo sets OUT_DIR"));

    // ICO supports PNG payloads, so reuse the Store package's unplated logos.
    let mut directory = vec![0, 0, 1, 0];
    directory.extend_from_slice(&(SIZES.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * SIZES.len() as u32;
    let mut images = Vec::new();
    for size in SIZES {
        let path = format!("windows/Assets/Square44x44Logo.targetsize-{size}_altform-unplated.png");
        println!("cargo:rerun-if-changed={path}");
        let png = fs::read(&path).unwrap_or_else(|error| panic!("read {path}: {error}"));
        let length = png.len() as u32;

        // The size bytes encode 256 as zero.
        directory.extend_from_slice(&[size as u8, size as u8, 0, 0]);
        directory.extend_from_slice(&1u16.to_le_bytes()); // Color planes
        directory.extend_from_slice(&32u16.to_le_bytes()); // Bits per pixel
        directory.extend_from_slice(&length.to_le_bytes());
        directory.extend_from_slice(&offset.to_le_bytes());
        offset += length;
        images.extend_from_slice(&png);
    }
    directory.extend_from_slice(&images);
    fs::write(out_dir.join("tape.ico"), directory).expect("write Windows icon");

    let resource = "windows/tape.rc";
    println!("cargo:rerun-if-changed={resource}");
    embed_resource::compile_for(
        resource,
        ["tape"],
        embed_resource::ParamsIncludeDirs([&out_dir]),
    )
    .manifest_required()
    .expect("embed Windows icon");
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
