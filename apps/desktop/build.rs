//! Embeds release metadata (`TAPE_RELEASE_TAG`, `TAPE_COMMIT_SHA`) at compile
//! time so the desktop updater knows which release this binary came from.

fn main() {
    println!("cargo:rerun-if-env-changed=TAPE_RELEASE_TAG");
    println!("cargo:rerun-if-env-changed=TAPE_COMMIT_SHA");

    let release_tag = std::env::var("TAPE_RELEASE_TAG").unwrap_or_default();
    let commit_sha = std::env::var("TAPE_COMMIT_SHA").unwrap_or_default();

    println!("cargo:rustc-env=TAPE_RELEASE_TAG={}", release_tag.trim());
    println!("cargo:rustc-env=TAPE_COMMIT_SHA={}", commit_sha.trim());
}
