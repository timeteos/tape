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

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
mod linux_e2e {
    use super::*;
    use std::collections::HashMap;
    use std::os::unix::fs::PermissionsExt;
    use std::sync::Arc;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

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

    struct SignedFixture {
        archive: Vec<u8>,
        mldsa_pub: Option<String>,
        rsa_pub: String,
        sums: Vec<u8>,
        mldsa_sig: Option<Vec<u8>>,
        rsa_sig: Vec<u8>,
    }

    fn build_signed_fixture(
        tmp: &Path,
        release_tag: &str,
        release_commit: &str,
        binary_body: &str,
        svg_body: &str,
        with_mldsa: bool,
    ) -> SignedFixture {
        let rsa_priv = tmp.join("rsa.pem");
        let rsa_pub = tmp.join("rsa.pub");
        assert!(
            Command::new("openssl")
                .args([
                    "genpkey",
                    "-algorithm",
                    "RSA",
                    "-pkeyopt",
                    "rsa_keygen_bits:2048",
                    "-out",
                ])
                .arg(&rsa_priv)
                .status()
                .unwrap()
                .success()
        );
        assert!(
            Command::new("openssl")
                .args(["pkey", "-in"])
                .arg(&rsa_priv)
                .args(["-pubout", "-out"])
                .arg(&rsa_pub)
                .status()
                .unwrap()
                .success()
        );

        let pkg = tmp.join("pkg");
        let bin_dir = pkg.join("tape/bin");
        let brand_dir = pkg.join("tape/share/tape/assets/brand");
        fs::create_dir_all(&bin_dir).unwrap();
        fs::create_dir_all(&brand_dir).unwrap();
        let bin_file = bin_dir.join("tape");
        fs::write(&bin_file, binary_body).unwrap();
        fs::set_permissions(&bin_file, fs::Permissions::from_mode(0o755)).unwrap();
        fs::write(brand_dir.join("tape.svg"), svg_body).unwrap();

        let archive_path = tmp.join(LINUX_ARCHIVE_NAME);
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

        let archive = fs::read(&archive_path).unwrap();
        let digest = Sha512::digest(&archive);
        let mut hex = String::with_capacity(digest.len() * 2);
        for b in digest {
            let _ = write!(&mut hex, "{b:02x}");
        }
        let sums = format!(
            "# tape-release: {release_tag} {release_commit}\n{hex}  {LINUX_ARCHIVE_NAME}\n"
        );
        let sums_path = tmp.join("SHA512SUMS");
        fs::write(&sums_path, &sums).unwrap();

        let rsa_sig_path = tmp.join("SHA512SUMS.rsa.sig");
        assert!(
            Command::new("openssl")
                .args([
                    "dgst",
                    "-sha512",
                    "-sigopt",
                    "rsa_padding_mode:pss",
                    "-sigopt",
                    "rsa_pss_saltlen:digest",
                    "-sign",
                ])
                .arg(&rsa_priv)
                .arg("-out")
                .arg(&rsa_sig_path)
                .arg(&sums_path)
                .status()
                .unwrap()
                .success()
        );

        let (mldsa_pub, mldsa_sig) = if with_mldsa {
            let mldsa_priv = tmp.join("mldsa.pem");
            let mldsa_pub_path = tmp.join("mldsa.pub");
            let sig_path = tmp.join("SHA512SUMS.sig");
            assert!(
                Command::new("openssl")
                    .args(["genpkey", "-algorithm", "ML-DSA-87", "-out"])
                    .arg(&mldsa_priv)
                    .status()
                    .unwrap()
                    .success()
            );
            assert!(
                Command::new("openssl")
                    .args(["pkey", "-in"])
                    .arg(&mldsa_priv)
                    .args(["-pubout", "-out"])
                    .arg(&mldsa_pub_path)
                    .status()
                    .unwrap()
                    .success()
            );
            assert!(
                Command::new("openssl")
                    .args(["pkeyutl", "-sign", "-inkey"])
                    .arg(&mldsa_priv)
                    .args(["-rawin", "-in"])
                    .arg(&sums_path)
                    .arg("-out")
                    .arg(&sig_path)
                    .status()
                    .unwrap()
                    .success()
            );
            (
                Some(fs::read_to_string(&mldsa_pub_path).unwrap()),
                Some(fs::read(&sig_path).unwrap()),
            )
        } else {
            (None, None)
        };

        SignedFixture {
            archive,
            mldsa_pub,
            rsa_pub: fs::read_to_string(&rsa_pub).unwrap(),
            sums: sums.into_bytes(),
            mldsa_sig,
            rsa_sig: fs::read(&rsa_sig_path).unwrap(),
        }
    }

    async fn run_install_roundtrip(prefer_mldsa: bool) {
        let tmp = tempfile::tempdir().unwrap();
        let fixture = build_signed_fixture(
            tmp.path(),
            "v2026.12.14-45",
            "deadbeef1234",
            "#!/bin/sh\necho new-version\n",
            "<svg>new</svg>",
            prefer_mldsa,
        );

        let release_json = serde_json::json!({
            "tag_name": "v2026.12.14-45",
            "commit": { "id": "deadbeef1234" },
            "_links": { "self": "https://gitlab.com/timete_OS/tape/-/releases/v2026.12.14-45" }
        });

        let mut routes = HashMap::new();
        routes.insert(
            "/api/latest".to_owned(),
            (200, serde_json::to_vec(&release_json).unwrap()),
        );
        routes.insert(
            format!("/releases/v2026.12.14-45/downloads/{LINUX_ARCHIVE_NAME}"),
            (200, fixture.archive.clone()),
        );
        routes.insert(
            "/releases/v2026.12.14-45/downloads/SHA512SUMS".to_owned(),
            (200, fixture.sums.clone()),
        );
        if let Some(sig) = &fixture.mldsa_sig {
            routes.insert(
                "/releases/v2026.12.14-45/downloads/SHA512SUMS.sig".to_owned(),
                (200, sig.clone()),
            );
        }
        routes.insert(
            "/releases/v2026.12.14-45/downloads/SHA512SUMS.rsa.sig".to_owned(),
            (200, fixture.rsa_sig.clone()),
        );

        let base = spawn_http_server(routes).await;

        let found =
            check_for_update_from(&format!("{base}/api/latest"), "v2026.12.13-42", "oldsha")
                .await
                .unwrap()
                .expect("expected update");
        assert_eq!(found.tag, "v2026.12.14-45");

        assert!(
            check_for_update_from(&format!("{base}/api/latest"), "v2026.12.14-45", "oldsha")
                .await
                .unwrap()
                .is_none()
        );
        assert!(
            check_for_update_from(&format!("{base}/api/missing"), "v2026.12.13-42", "oldsha")
                .await
                .unwrap()
                .is_none()
        );

        let install_root = tmp.path().join("home");
        let exe_path = install_root.join(".local/bin/tape");
        let data_dir = install_root.join(".local/share/tape");
        let assets_dir = data_dir.join("assets");
        let icon_path =
            install_root.join(".local/share/icons/hicolor/scalable/apps/com.timo_obrecht.tape.svg");
        fs::create_dir_all(exe_path.parent().unwrap()).unwrap();
        fs::create_dir_all(assets_dir.join("brand")).unwrap();
        fs::create_dir_all(data_dir.join("files")).unwrap();
        fs::create_dir_all(icon_path.parent().unwrap()).unwrap();

        fs::write(&exe_path, "old-binary").unwrap();
        fs::write(assets_dir.join("brand/tape.svg"), "<svg>old</svg>").unwrap();
        fs::write(data_dir.join("device.db"), "precious-db").unwrap();
        fs::write(data_dir.join("files/track.flac"), "audio-bytes").unwrap();
        fs::write(&icon_path, "<svg>old-icon</svg>").unwrap();

        let target = InstallTarget {
            current_tag: "v2026.12.13-42",
            current_commit: "oldsha",
            download_base: &format!("{base}/releases"),
            mldsa_pub_pem: fixture.mldsa_pub.as_deref().unwrap_or(""),
            rsa_pub_pem: &fixture.rsa_pub,
            prefer_mldsa,
            exe_path: &exe_path,
            assets_dir: &assets_dir,
            icon_path: Some(&icon_path),
        };
        let installed = install_update_into(&found, &target).await.unwrap();

        assert_eq!(installed.restart_exe, exe_path);
        assert_eq!(installed.used_rsa_fallback, !prefer_mldsa);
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
        assert_eq!(
            fs::read_to_string(data_dir.join("files/track.flac")).unwrap(),
            "audio-bytes"
        );

        // Tampered manifest is rejected without touching installed files.
        let mut bad_routes = HashMap::new();
        let mut tampered_sums = fixture.sums.clone();
        tampered_sums.extend_from_slice(b"tampered\n");
        bad_routes.insert(
            "/releases/v2026.12.14-45/downloads/SHA512SUMS".to_owned(),
            (200, tampered_sums),
        );
        if let Some(sig) = &fixture.mldsa_sig {
            bad_routes.insert(
                "/releases/v2026.12.14-45/downloads/SHA512SUMS.sig".to_owned(),
                (200, sig.clone()),
            );
        }
        bad_routes.insert(
            "/releases/v2026.12.14-45/downloads/SHA512SUMS.rsa.sig".to_owned(),
            (200, fixture.rsa_sig.clone()),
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

        // Rollback attack: validly signed older manifest served under a newer tag is rejected.
        let old_tmp = tempfile::tempdir().unwrap();
        let old_fixture = build_signed_fixture(
            old_tmp.path(),
            "v2026.12.13-41",
            "ancient1234",
            "old-payload",
            "<svg>old</svg>",
            prefer_mldsa,
        );
        let mut rollback_routes = HashMap::new();
        rollback_routes.insert(
            "/releases/v2026.12.14-45/downloads/SHA512SUMS".to_owned(),
            (200, old_fixture.sums),
        );
        if let Some(sig) = old_fixture.mldsa_sig {
            rollback_routes.insert(
                "/releases/v2026.12.14-45/downloads/SHA512SUMS.sig".to_owned(),
                (200, sig),
            );
        }
        rollback_routes.insert(
            "/releases/v2026.12.14-45/downloads/SHA512SUMS.rsa.sig".to_owned(),
            (200, old_fixture.rsa_sig),
        );
        let rollback_base = spawn_http_server(rollback_routes).await;
        let rollback_target = InstallTarget {
            download_base: &format!("{rollback_base}/releases"),
            mldsa_pub_pem: old_fixture.mldsa_pub.as_deref().unwrap_or(""),
            rsa_pub_pem: &old_fixture.rsa_pub,
            ..target
        };
        let rollback_err = install_update_into(&found, &rollback_target)
            .await
            .unwrap_err();
        assert!(
            rollback_err.contains("does not match expected"),
            "unexpected rollback error: {rollback_err}"
        );
    }

    #[test]
    fn installs_via_rsa_fallback_and_rejects_tampering_and_rollbacks() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(run_install_roundtrip(false));
    }

    #[test]
    fn installs_via_mldsa87_when_supported_by_host_openssl() {
        if !openssl_supports_mldsa87() {
            return;
        }
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(run_install_roundtrip(true));
    }
}
