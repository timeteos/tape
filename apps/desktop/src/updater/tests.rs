use super::*;

#[test]
fn compares_calver_and_semver_without_downgrades() {
    assert!(!is_newer("v2026.12.13-42", None, "v2026.12.13-42", ""));
    assert!(!is_newer(
        "v2026.12.14-43",
        Some("abc12345"),
        "v2026.12.13-42",
        "abc12345"
    ));
    assert!(is_newer("v2026.12.13-43", None, "v2026.12.13-42", ""));
    assert!(is_newer("v2026.12.14-1", None, "v2026.12.13-99", ""));
    assert!(!is_newer("v2026.12.13-41", None, "v2026.12.13-42", ""));
    assert!(!is_newer("v2026.12.12-99", None, "v2026.12.13-1", ""));

    assert!(is_newer("v0.2.0", None, "v0.1.9", ""));
    assert!(!is_newer("v0.1.8", None, "v0.1.9", ""));
    assert!(is_newer("v1.0.0", None, "v2026.12.13-42", ""));
    assert!(!is_newer("v2026.12.13-42", None, "v1.0.0", ""));

    // Invalid or path-traversal tags are always rejected, even on dev builds.
    assert!(!is_newer("weird-tag", None, "v2026.12.13-42", ""));
    assert!(!is_newer("weird-tag", None, "", ""));
    assert!(!is_newer("../v1.0.0", None, "", ""));
    assert!(!is_newer("v1.0.0/../../evil", None, "", ""));
}

#[test]
fn formats_current_and_target_versions() {
    assert_eq!(
        format_current_version("v2026.12.15-4", "deadbeefcafebabe", "0.0.0"),
        "v2026.12.15-4 · commit deadbeef"
    );
    assert_eq!(
        format_current_version("v2026.12.15-4", "", "0.0.0"),
        "v2026.12.15-4"
    );
    assert_eq!(
        format_current_version("", "deadbeefcafebabe", "0.0.0"),
        "Development build · commit deadbeef"
    );
    assert_eq!(
        format_current_version("", "", "0.0.0"),
        "Development build (0.0.0)"
    );

    let release = ReleaseInfo {
        tag: "v2026.12.15-4".to_owned(),
        commit_sha: Some("1234567890abcdef".to_owned()),
        released_at: Some("2026-12-15T14:03:22.000Z".to_owned()),
        release_url: "https://gitlab.com/timete_OS/tape/-/releases/v2026.12.15-4".to_owned(),
        has_platform_package: true,
    };
    assert_eq!(
        format_release_summary(&release),
        "v2026.12.15-4 · 2026-12-15 · commit 12345678"
    );
}

#[test]
fn detects_macos_app_bundle_paths() {
    assert_eq!(
        macos_app_bundle_path(Path::new("/Applications/Tape.app/Contents/MacOS/tape")),
        Some(PathBuf::from("/Applications/Tape.app"))
    );
    assert_eq!(
        macos_app_bundle_path(Path::new("/Users/poad/tape/target/debug/tape")),
        None
    );
    assert!(is_read_only_macos_bundle(Path::new(
        "/Volumes/Tape/Tape.app"
    )));
    assert!(is_read_only_macos_bundle(Path::new(
        "/private/var/folders/xx/yy/T/AppTranslocation/1234/d/Tape.app"
    )));
    assert!(!is_read_only_macos_bundle(Path::new(
        "/Applications/Tape.app"
    )));
}

#[cfg(any(
    all(target_os = "linux", target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64"),
    all(target_os = "windows", target_arch = "x86_64"),
))]
mod e2e {
    use super::install::RELEASE_SIGNING_PUB;
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    use super::install::verify_macos_codesign;
    #[cfg(unix)]
    use super::install::{InstallTarget, ensure_dir_writable, install_update_into};
    use super::*;
    use ml_dsa::{MlDsa87, Seed, SigningKey, VerifyingKey, signature::Keypair};
    use pkcs8::{DecodePublicKey, EncodePublicKey, der::pem::LineEnding};
    use sha2::{Digest, Sha512};
    use std::collections::HashMap;
    use std::fmt::Write as _;
    use std::fs;
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;
    #[cfg(unix)]
    use std::process::Command;
    use std::sync::Arc;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    #[test]
    fn parses_committed_mldsa87_public_key() {
        VerifyingKey::<MlDsa87>::from_public_key_pem(RELEASE_SIGNING_PUB)
            .expect("committed ci/release-signing.pub must decode as ML-DSA-87 SPKI PEM");
    }

    #[cfg(unix)]
    #[test]
    fn write_probe_does_not_follow_symlinks() {
        let tmp = tempfile::tempdir().unwrap();
        let victim = tmp.path().join("victim");
        fs::write(&victim, "keep-me").unwrap();
        let predictable = tmp
            .path()
            .join(format!(".tape-update-probe.{}", std::process::id()));
        std::os::unix::fs::symlink(&victim, &predictable).unwrap();

        ensure_dir_writable(tmp.path()).unwrap();
        assert_eq!(fs::read_to_string(&victim).unwrap(), "keep-me");
    }

    async fn spawn_http_server(routes: HashMap<String, (u16, Vec<u8>)>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let routes = Arc::new(routes);
        tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else {
                    break;
                };
                let routes = routes.clone();
                tokio::spawn(async move {
                    let mut buf = [0u8; 4096];
                    let Ok(n) = stream.read(&mut buf).await else {
                        return;
                    };
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let path = req
                        .lines()
                        .next()
                        .and_then(|line| line.split_whitespace().nth(1))
                        .unwrap_or("/");
                    let (status, body) = routes
                        .get(path)
                        .cloned()
                        .unwrap_or_else(|| (404, b"not found".to_vec()));
                    let header = format!(
                        "HTTP/1.1 {status} OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = stream.write_all(header.as_bytes()).await;
                    let _ = stream.write_all(&body).await;
                });
            }
        });
        format!("http://{addr}")
    }

    struct SignedManifest {
        pub_pem: String,
        sums: Vec<u8>,
        sig: Vec<u8>,
    }

    fn sign_manifest(seed_byte: u8, sums: &str) -> SignedManifest {
        let seed = Seed::from([seed_byte; 32]);
        let signing_key = SigningKey::<MlDsa87>::from_seed(&seed);
        let pub_pem = signing_key
            .verifying_key()
            .to_public_key_pem(LineEnding::LF)
            .unwrap();
        let sig = signing_key
            .expanded_key()
            .sign_deterministic(sums.as_bytes(), b"")
            .unwrap()
            .encode()
            .to_vec();
        SignedManifest {
            pub_pem,
            sums: sums.as_bytes().to_vec(),
            sig,
        }
    }

    fn sha512_hex(bytes: &[u8]) -> String {
        let digest = Sha512::digest(bytes);
        let mut hex = String::with_capacity(digest.len() * 2);
        for b in digest {
            let _ = write!(&mut hex, "{b:02x}");
        }
        hex
    }

    #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
    #[tokio::test]
    async fn windows_verifies_a_signed_download_before_replacing_the_executable() {
        use super::install::download_and_verify_archive;
        use super::windows::replace_executable;

        let install = tempfile::tempdir().unwrap();
        let target = install.path().join("tape.exe");
        let library = install.path().join("device.db");
        let old_binary = b"old tape";
        let new_binary = b"new tape";
        fs::write(&target, old_binary).unwrap();
        fs::write(&library, b"library data").unwrap();

        let release_tag = "v2026.12.16-20";
        let current_tag = "v2026.12.15-18";
        let signed = sign_manifest(
            7,
            &format!(
                "# tape-release: {release_tag} newcommit\n{}  {PLATFORM_ARCHIVE_NAME}\n",
                sha512_hex(new_binary)
            ),
        );
        let release = ReleaseInfo {
            tag: release_tag.into(),
            commit_sha: Some("newcommit".into()),
            released_at: None,
            release_url: String::new(),
            has_platform_package: true,
        };
        let routes = |binary: Vec<u8>| {
            let prefix = format!("/{release_tag}/downloads");
            HashMap::from([
                (format!("{prefix}/SHA512SUMS"), (200, signed.sums.clone())),
                (
                    format!("{prefix}/SHA512SUMS.sig"),
                    (200, signed.sig.clone()),
                ),
                (format!("{prefix}/{PLATFORM_ARCHIVE_NAME}"), (200, binary)),
            ])
        };
        let stage = tempfile::tempdir_in(install.path()).unwrap();

        let corrupt = spawn_http_server(routes(b"corrupt tape".to_vec())).await;
        let result = download_and_verify_archive(
            &release,
            current_tag,
            "oldcommit",
            &corrupt,
            &signed.pub_pem,
            PLATFORM_ARCHIVE_NAME,
            stage.path(),
        )
        .await;
        assert!(result.unwrap_err().contains("checksum mismatch"));
        assert_eq!(fs::read(&target).unwrap(), old_binary);

        let valid = spawn_http_server(routes(new_binary.to_vec())).await;
        let (download, hash) = download_and_verify_archive(
            &release,
            current_tag,
            "oldcommit",
            &valid,
            &signed.pub_pem,
            PLATFORM_ARCHIVE_NAME,
            stage.path(),
        )
        .await
        .unwrap();

        let installed_hash = sha512_hex(old_binary);
        replace_executable(&download, &target, &installed_hash, &hash).unwrap();
        assert_eq!(fs::read(&target).unwrap(), new_binary);
        assert_eq!(fs::read(&library).unwrap(), b"library data");
        let stale = replace_executable(&download, &target, &installed_hash, &hash);
        assert!(stale.unwrap_err().contains("checksum mismatch"));
    }

    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    fn build_linux_archive(tmp: &Path, binary_body: &str, svg_body: &str) -> Vec<u8> {
        let pkg = tmp.join("pkg");
        let bin_dir = pkg.join("tape/bin");
        let brand_dir = pkg.join("tape/share/tape/assets/brand");
        fs::create_dir_all(&bin_dir).unwrap();
        fs::create_dir_all(&brand_dir).unwrap();
        let bin_file = bin_dir.join("tape");
        fs::write(&bin_file, binary_body).unwrap();
        fs::set_permissions(&bin_file, fs::Permissions::from_mode(0o755)).unwrap();
        fs::write(brand_dir.join("tape.svg"), svg_body).unwrap();

        let archive_path = tmp.join(PLATFORM_ARCHIVE_NAME);
        assert!(
            Command::new("tar")
                .arg("-C")
                .arg(&pkg)
                .arg("-czf")
                .arg(&archive_path)
                .arg("tape")
                .status()
                .unwrap()
                .success()
        );
        fs::read(&archive_path).unwrap()
    }

    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    #[test]
    fn linux_installs_via_mldsa87_and_rejects_tampering_and_rollbacks() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async {
            let tmp = tempfile::tempdir().unwrap();
            let archive = build_linux_archive(
                tmp.path(),
                "#!/bin/sh\necho new-version\n",
                "<svg>new</svg>",
            );
            let sums_text = format!(
                "# tape-release: v2026.12.14-45 deadbeef1234\n{}  {PLATFORM_ARCHIVE_NAME}\n",
                sha512_hex(&archive)
            );
            let signed = sign_manifest(7, &sums_text);

            let release_json = serde_json::json!({
                "tag_name": "v2026.12.14-45",
                "released_at": "2026-12-14T10:00:00.000Z",
                "commit": { "id": "deadbeef1234" },
                "assets": { "links": [{ "name": PLATFORM_ARCHIVE_NAME }] },
                "_links": { "self": "https://gitlab.com/timete_OS/tape/-/releases/v2026.12.14-45" }
            });

            let mut routes = HashMap::new();
            routes.insert(
                "/api/latest".to_owned(),
                (200, serde_json::to_vec(&release_json).unwrap()),
            );
            routes.insert(
                format!("/releases/v2026.12.14-45/downloads/{PLATFORM_ARCHIVE_NAME}"),
                (200, archive),
            );
            routes.insert(
                "/releases/v2026.12.14-45/downloads/SHA512SUMS".to_owned(),
                (200, signed.sums.clone()),
            );
            routes.insert(
                "/releases/v2026.12.14-45/downloads/SHA512SUMS.sig".to_owned(),
                (200, signed.sig.clone()),
            );
            let base = spawn_http_server(routes).await;

            let found =
                check_for_update_from(&format!("{base}/api/latest"), "v2026.12.13-42", "oldsha")
                    .await
                    .unwrap()
                    .expect("expected update");
            assert_eq!(found.tag, "v2026.12.14-45");
            assert!(found.has_platform_package);

            let install_root = tmp.path().join("home");
            let exe_path = install_root.join(".local/bin/tape");
            let data_dir = install_root.join(".local/share/tape");
            let assets_dir = data_dir.join("assets");
            let icon_path = install_root
                .join(".local/share/icons/hicolor/scalable/apps/com.timo_obrecht.tape.svg");
            fs::create_dir_all(exe_path.parent().unwrap()).unwrap();
            fs::create_dir_all(assets_dir.join("brand")).unwrap();
            fs::create_dir_all(data_dir.join("files")).unwrap();
            fs::create_dir_all(icon_path.parent().unwrap()).unwrap();

            fs::write(&exe_path, "old-binary").unwrap();
            fs::write(assets_dir.join("brand/tape.svg"), "<svg>old</svg>").unwrap();
            fs::write(data_dir.join("device.db"), "precious-db").unwrap();
            fs::write(&icon_path, "<svg>old-icon</svg>").unwrap();

            let target = InstallTarget {
                current_tag: "v2026.12.13-42",
                current_commit: "oldsha",
                download_base: &format!("{base}/releases"),
                mldsa_pub_pem: &signed.pub_pem,
                exe_path: &exe_path,
                assets_dir: &assets_dir,
                icon_path: Some(&icon_path),
            };
            let installed = install_update_into(&found, &target).await.unwrap();
            let super::super::RestartTarget::Installed(path) = installed.restart_target;
            assert_eq!(path, exe_path);
            assert_eq!(
                fs::read_to_string(&exe_path).unwrap(),
                "#!/bin/sh\necho new-version\n"
            );
            assert_eq!(
                fs::metadata(&exe_path).unwrap().permissions().mode() & 0o111,
                0o111
            );
            assert_eq!(
                fs::read_to_string(assets_dir.join("brand/tape.svg")).unwrap(),
                "<svg>new</svg>"
            );
            assert_eq!(fs::read_to_string(&icon_path).unwrap(), "<svg>new</svg>");
            assert_eq!(
                fs::read_to_string(data_dir.join("device.db")).unwrap(),
                "precious-db"
            );

            // Tampered manifest is rejected.
            let mut bad_routes = HashMap::new();
            let mut tampered_sums = signed.sums.clone();
            tampered_sums.extend_from_slice(b"tampered\n");
            bad_routes.insert(
                "/releases/v2026.12.14-45/downloads/SHA512SUMS".to_owned(),
                (200, tampered_sums),
            );
            bad_routes.insert(
                "/releases/v2026.12.14-45/downloads/SHA512SUMS.sig".to_owned(),
                (200, signed.sig.clone()),
            );
            let bad_base = spawn_http_server(bad_routes).await;
            let bad_target = InstallTarget {
                download_base: &format!("{bad_base}/releases"),
                ..target
            };
            let err = install_update_into(&found, &bad_target).await.unwrap_err();
            assert!(
                err.contains("signature verification failed"),
                "unexpected error: {err}"
            );

            // Rollback attack is rejected.
            let old_sums = format!(
                "# tape-release: v2026.12.13-41 ancient1234\n{}  {PLATFORM_ARCHIVE_NAME}\n",
                sha512_hex(b"old")
            );
            let old_signed = sign_manifest(9, &old_sums);
            let mut rollback_routes = HashMap::new();
            rollback_routes.insert(
                "/releases/v2026.12.14-45/downloads/SHA512SUMS".to_owned(),
                (200, old_signed.sums),
            );
            rollback_routes.insert(
                "/releases/v2026.12.14-45/downloads/SHA512SUMS.sig".to_owned(),
                (200, old_signed.sig),
            );
            let rollback_base = spawn_http_server(rollback_routes).await;
            let rollback_target = InstallTarget {
                download_base: &format!("{rollback_base}/releases"),
                mldsa_pub_pem: &old_signed.pub_pem,
                ..target
            };
            let rollback_err = install_update_into(&found, &rollback_target)
                .await
                .unwrap_err();
            assert!(
                rollback_err.contains("does not match expected"),
                "unexpected rollback error: {rollback_err}"
            );
        });
    }

    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    fn build_macos_bundle(
        app_bundle: &Path,
        bundle_id: &str,
        version: &str,
        binary_body: &str,
        svg_body: &str,
    ) {
        let macos_dir = app_bundle.join("Contents/MacOS");
        let brand_dir = app_bundle.join("Contents/Resources/assets/brand");
        fs::create_dir_all(&macos_dir).unwrap();
        fs::create_dir_all(&brand_dir).unwrap();

        let bin_file = macos_dir.join("tape");
        fs::write(&bin_file, binary_body).unwrap();
        fs::set_permissions(&bin_file, fs::Permissions::from_mode(0o755)).unwrap();
        fs::write(brand_dir.join("tape.svg"), svg_body).unwrap();

        let plist = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleIdentifier</key><string>{bundle_id}</string>
  <key>CFBundleName</key><string>Tape</string>
  <key>CFBundleExecutable</key><string>tape</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleVersion</key><string>0.20261214.45</string>
  <key>CFBundleShortVersionString</key><string>{version}</string>
</dict></plist>
"#
        );
        fs::write(app_bundle.join("Contents/Info.plist"), plist).unwrap();

        assert!(
            Command::new("codesign")
                .args(["--force", "--deep", "--sign", "-"])
                .arg(app_bundle)
                .status()
                .unwrap()
                .success()
        );
    }

    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    fn build_macos_dmg(
        tmp: &Path,
        bundle_id: &str,
        version: &str,
        binary_body: &str,
        svg_body: &str,
    ) -> Vec<u8> {
        let image_root = tmp.join("dmg-src");
        let bundle = image_root.join("Tape.app");
        build_macos_bundle(&bundle, bundle_id, version, binary_body, svg_body);

        let dmg_path = tmp.join(PLATFORM_ARCHIVE_NAME);
        assert!(
            Command::new("hdiutil")
                .args([
                    "create",
                    "-ov",
                    "-format",
                    "UDZO",
                    "-volname",
                    "Tape",
                    "-srcfolder"
                ])
                .arg(&image_root)
                .arg(&dmg_path)
                .status()
                .unwrap()
                .success()
        );
        fs::read(&dmg_path).unwrap()
    }

    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    #[test]
    fn macos_installs_dmg_via_mldsa87_and_rejects_tampering_and_rollbacks() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async {
            let tmp = tempfile::tempdir().unwrap();
            let dmg = build_macos_dmg(
                tmp.path(),
                "com.tape.desktop",
                "2026.12.14",
                "#!/bin/sh\necho new-macos-version\n",
                "<svg>new-macos</svg>",
            );
            let sums_text = format!(
                "# tape-release: v2026.12.14-45 deadbeef1234\n{}  {PLATFORM_ARCHIVE_NAME}\n",
                sha512_hex(&dmg)
            );
            let signed = sign_manifest(11, &sums_text);

            let release_json = serde_json::json!({
                "tag_name": "v2026.12.14-45",
                "released_at": "2026-12-14T10:00:00.000Z",
                "commit": { "id": "deadbeef1234" },
                "assets": {
                    "links": [
                        { "name": "tape-linux-x86_64.tar.gz" },
                        { "name": PLATFORM_ARCHIVE_NAME }
                    ]
                },
                "_links": { "self": "https://gitlab.com/timete_OS/tape/-/releases/v2026.12.14-45" }
            });
            let linux_only_json = serde_json::json!({
                "tag_name": "v2026.12.14-46",
                "released_at": "2026-12-14T11:00:00.000Z",
                "commit": { "id": "cafebabe5678" },
                "assets": {
                    "links": [{ "name": "tape-linux-x86_64.tar.gz" }]
                }
            });

            let no_assets_json = serde_json::json!({
                "tag_name": "v2026.12.14-47",
                "released_at": "2026-12-14T12:00:00.000Z",
                "commit": { "id": "abcdef012345" }
            });

            let mut routes = HashMap::new();
            routes.insert(
                "/api/latest".to_owned(),
                (200, serde_json::to_vec(&release_json).unwrap()),
            );
            routes.insert(
                "/api/linux-only".to_owned(),
                (200, serde_json::to_vec(&linux_only_json).unwrap()),
            );
            routes.insert(
                "/api/no-assets".to_owned(),
                (200, serde_json::to_vec(&no_assets_json).unwrap()),
            );
            routes.insert(
                format!("/releases/v2026.12.14-45/downloads/{PLATFORM_ARCHIVE_NAME}"),
                (200, dmg),
            );
            routes.insert(
                "/releases/v2026.12.14-45/downloads/SHA512SUMS".to_owned(),
                (200, signed.sums.clone()),
            );
            routes.insert(
                "/releases/v2026.12.14-45/downloads/SHA512SUMS.sig".to_owned(),
                (200, signed.sig.clone()),
            );
            let base = spawn_http_server(routes).await;

            let found =
                check_for_update_from(&format!("{base}/api/latest"), "v2026.12.13-42", "oldsha")
                    .await
                    .unwrap()
                    .expect("expected update");
            assert_eq!(found.tag, "v2026.12.14-45");
            assert_eq!(
                found.released_at.as_deref(),
                Some("2026-12-14T10:00:00.000Z")
            );
            assert!(found.has_platform_package);

            let linux_only = check_for_update_from(
                &format!("{base}/api/linux-only"),
                "v2026.12.13-42",
                "oldsha",
            )
            .await
            .unwrap()
            .expect("expected release");
            assert!(!linux_only.has_platform_package);

            let no_assets =
                check_for_update_from(&format!("{base}/api/no-assets"), "v2026.12.13-42", "oldsha")
                    .await
                    .unwrap()
                    .expect("expected release");
            assert!(!no_assets.has_platform_package);

            let apps_dir = tmp.path().join("Applications");
            let app_bundle = apps_dir.join("Tape.app");
            build_macos_bundle(
                &app_bundle,
                "com.tape.desktop",
                "2026.12.13",
                "#!/bin/sh\necho old-macos-version\n",
                "<svg>old-macos</svg>",
            );

            let target = InstallTarget {
                current_tag: "v2026.12.13-42",
                current_commit: "oldsha",
                download_base: &format!("{base}/releases"),
                mldsa_pub_pem: &signed.pub_pem,
                app_bundle: &app_bundle,
            };
            let installed = install_update_into(&found, &target).await.unwrap();
            let super::super::RestartTarget::Installed(path) = installed.restart_target;
            assert_eq!(path, app_bundle);
            assert_eq!(
                fs::read_to_string(app_bundle.join("Contents/MacOS/tape")).unwrap(),
                "#!/bin/sh\necho new-macos-version\n"
            );
            assert_eq!(
                fs::read_to_string(app_bundle.join("Contents/Resources/assets/brand/tape.svg"))
                    .unwrap(),
                "<svg>new-macos</svg>"
            );
            assert!(
                fs::read_to_string(app_bundle.join("Contents/Info.plist"))
                    .unwrap()
                    .contains("<string>2026.12.14</string>")
            );
            verify_macos_codesign(&app_bundle, None).unwrap();

            // Tampered manifest is rejected without touching installed Tape.app.
            let mut bad_routes = HashMap::new();
            let mut tampered_sums = signed.sums.clone();
            tampered_sums.extend_from_slice(b"tampered\n");
            bad_routes.insert(
                "/releases/v2026.12.14-45/downloads/SHA512SUMS".to_owned(),
                (200, tampered_sums),
            );
            bad_routes.insert(
                "/releases/v2026.12.14-45/downloads/SHA512SUMS.sig".to_owned(),
                (200, signed.sig.clone()),
            );
            let bad_base = spawn_http_server(bad_routes).await;
            let bad_target = InstallTarget {
                download_base: &format!("{bad_base}/releases"),
                ..target
            };
            let err = install_update_into(&found, &bad_target).await.unwrap_err();
            assert!(
                err.contains("signature verification failed"),
                "unexpected error: {err}"
            );

            // Rollback attack is rejected.
            let old_sums = format!(
                "# tape-release: v2026.12.13-41 ancient1234\n{}  {PLATFORM_ARCHIVE_NAME}\n",
                sha512_hex(b"old")
            );
            let old_signed = sign_manifest(13, &old_sums);
            let mut rollback_routes = HashMap::new();
            rollback_routes.insert(
                "/releases/v2026.12.14-45/downloads/SHA512SUMS".to_owned(),
                (200, old_signed.sums),
            );
            rollback_routes.insert(
                "/releases/v2026.12.14-45/downloads/SHA512SUMS.sig".to_owned(),
                (200, old_signed.sig),
            );
            let rollback_base = spawn_http_server(rollback_routes).await;
            let rollback_target = InstallTarget {
                download_base: &format!("{rollback_base}/releases"),
                mldsa_pub_pem: &old_signed.pub_pem,
                ..target
            };
            let rollback_err = install_update_into(&found, &rollback_target)
                .await
                .unwrap_err();
            assert!(
                rollback_err.contains("does not match expected"),
                "unexpected rollback error: {rollback_err}"
            );

            // Manifest missing the macOS DMG fails fast before downloading.
            let missing_dmg_sums =
                "# tape-release: v2026.12.14-45 deadbeef1234\n0000  tape-linux-x86_64.tar.gz\n";
            let missing_signed = sign_manifest(15, missing_dmg_sums);
            let mut missing_routes = HashMap::new();
            missing_routes.insert(
                "/releases/v2026.12.14-45/downloads/SHA512SUMS".to_owned(),
                (200, missing_signed.sums),
            );
            missing_routes.insert(
                "/releases/v2026.12.14-45/downloads/SHA512SUMS.sig".to_owned(),
                (200, missing_signed.sig),
            );
            let missing_base = spawn_http_server(missing_routes).await;
            let missing_target = InstallTarget {
                download_base: &format!("{missing_base}/releases"),
                mldsa_pub_pem: &missing_signed.pub_pem,
                ..target
            };
            let missing_err = install_update_into(&found, &missing_target)
                .await
                .unwrap_err();
            assert!(
                missing_err.contains("was not listed in SHA512SUMS"),
                "unexpected missing-dmg error: {missing_err}"
            );

            // Rollback attack with matching older tag is rejected by version check.
            let older_release = ReleaseInfo {
                tag: "v2026.12.13-41".to_owned(),
                commit_sha: Some("ancient1234".to_owned()),
                released_at: None,
                release_url: "https://gitlab.com/timete_OS/tape/-/releases/v2026.12.13-41"
                    .to_owned(),
                has_platform_package: true,
            };
            let matching_old_sums = format!(
                "# tape-release: v2026.12.13-41 ancient1234\n{}  {PLATFORM_ARCHIVE_NAME}\n",
                sha512_hex(b"old")
            );
            let matching_old_signed = sign_manifest(17, &matching_old_sums);
            let mut older_routes = HashMap::new();
            older_routes.insert(
                "/releases/v2026.12.13-41/downloads/SHA512SUMS".to_owned(),
                (200, matching_old_signed.sums),
            );
            older_routes.insert(
                "/releases/v2026.12.13-41/downloads/SHA512SUMS.sig".to_owned(),
                (200, matching_old_signed.sig),
            );
            let older_base = spawn_http_server(older_routes).await;
            let older_target = InstallTarget {
                download_base: &format!("{older_base}/releases"),
                mldsa_pub_pem: &matching_old_signed.pub_pem,
                ..target
            };
            let older_err = install_update_into(&older_release, &older_target)
                .await
                .unwrap_err();
            assert!(
                older_err.contains("refusing to install non-newer signed release"),
                "unexpected same-tag rollback error: {older_err}"
            );

            // Corrupted archive bytes fail SHA-512 verification without touching Tape.app.
            let mut corrupt_routes = HashMap::new();
            corrupt_routes.insert(
                "/releases/v2026.12.14-45/downloads/SHA512SUMS".to_owned(),
                (200, signed.sums.clone()),
            );
            corrupt_routes.insert(
                "/releases/v2026.12.14-45/downloads/SHA512SUMS.sig".to_owned(),
                (200, signed.sig.clone()),
            );
            corrupt_routes.insert(
                format!("/releases/v2026.12.14-45/downloads/{PLATFORM_ARCHIVE_NAME}"),
                (200, b"corrupted-dmg-bytes".to_vec()),
            );
            let corrupt_base = spawn_http_server(corrupt_routes).await;
            let corrupt_target = InstallTarget {
                download_base: &format!("{corrupt_base}/releases"),
                ..target
            };
            let corrupt_err = install_update_into(&found, &corrupt_target)
                .await
                .unwrap_err();
            assert!(
                corrupt_err.contains("SHA-512 checksum mismatch"),
                "unexpected checksum error: {corrupt_err}"
            );

            // Wrong bundle identifier inside DMG is rejected without touching Tape.app.
            let bad_bundle_tmp = tempfile::tempdir().unwrap();
            let bad_dmg = build_macos_dmg(
                bad_bundle_tmp.path(),
                "com.evil.impostor",
                "2026.12.14",
                "#!/bin/sh\necho impostor\n",
                "<svg>impostor</svg>",
            );
            let bad_bundle_sums = format!(
                "# tape-release: v2026.12.14-45 deadbeef1234\n{}  {PLATFORM_ARCHIVE_NAME}\n",
                sha512_hex(&bad_dmg)
            );
            let bad_bundle_signed = sign_manifest(19, &bad_bundle_sums);
            let mut bad_bundle_routes = HashMap::new();
            bad_bundle_routes.insert(
                "/releases/v2026.12.14-45/downloads/SHA512SUMS".to_owned(),
                (200, bad_bundle_signed.sums),
            );
            bad_bundle_routes.insert(
                "/releases/v2026.12.14-45/downloads/SHA512SUMS.sig".to_owned(),
                (200, bad_bundle_signed.sig),
            );
            bad_bundle_routes.insert(
                format!("/releases/v2026.12.14-45/downloads/{PLATFORM_ARCHIVE_NAME}"),
                (200, bad_dmg),
            );
            let bad_bundle_base = spawn_http_server(bad_bundle_routes).await;
            let bad_bundle_target = InstallTarget {
                download_base: &format!("{bad_bundle_base}/releases"),
                mldsa_pub_pem: &bad_bundle_signed.pub_pem,
                ..target
            };
            let bad_bundle_err = install_update_into(&found, &bad_bundle_target)
                .await
                .unwrap_err();
            assert!(
                bad_bundle_err.contains("bundle identifier mismatch"),
                "unexpected bundle id error: {bad_bundle_err}"
            );
            assert_eq!(
                fs::read_to_string(app_bundle.join("Contents/MacOS/tape")).unwrap(),
                "#!/bin/sh\necho new-macos-version\n"
            );
        });
    }
}
