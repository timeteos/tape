use super::*;

fn library() -> LibraryCounts {
    LibraryCounts {
        install_id: "00000000-0000-4000-8000-000000000000".to_owned(),
        library: "0123456789abcdef".to_owned(),
        tracks: 2,
        local_tracks: 1,
        library_bytes: 2_000,
        local_bytes: 1_000,
        operations: 7,
        devices: 1,
        libraries: 1,
        auto_download_library: false,
        auto_download_tags: 3,
        disk_bytes: Some(500_000_000_000),
        disk_free_bytes: Some(100_000_000_000),
    }
}

fn desktop() -> TelemetryClient {
    TelemetryClient {
        app_version: "dev".to_owned(),
        os_version: Some("Some OS (x86_64)".to_owned()),
        previous_run_clean: Some(true),
        gpu: Some("Some GPU".to_owned()),
        gpu_driver: Some("driver 1.0".to_owned()),
        gpu_software: Some(false),
        display_scale: Some(2.),
    }
}

/// The fields `infra/ingest/telemetry/index.mjs` takes: it refuses any other.
pub(crate) const ENDPOINT_FIELDS: &[&str] = &[
    "kind",
    "install_id",
    "library",
    "tracks",
    "local_tracks",
    "library_bytes",
    "local_bytes",
    "operations",
    "devices",
    "libraries",
    "auto_download_library",
    "auto_download_tags",
    "disk_bytes",
    "disk_free_bytes",
    "app_version",
    "platform",
    "os_version",
    "timezone",
    "utc_offset_minutes",
    "locale",
    "previous_run_clean",
    "device_model",
    "cpu",
    "cpu_cores",
    "memory_bytes",
    "gpu",
    "gpu_driver",
    "gpu_software",
    "display_scale",
];

/// Exactly the endpoint's fields: optional ones are sent as null.
pub(crate) fn assert_endpoint_fields(body: &serde_json::Value) {
    let object = body.as_object().unwrap();
    for name in object.keys() {
        assert!(
            ENDPOINT_FIELDS.contains(&name.as_str()),
            "unexpected {name}"
        );
    }
    for name in ENDPOINT_FIELDS {
        assert!(object.contains_key(*name), "missing {name}");
    }
}

#[test]
fn the_ping_is_one_flat_object_of_the_endpoint_s_fields() {
    let body = serde_json::to_value(Ping::new(PingKind::Startup, library(), desktop())).unwrap();
    if std::env::var_os("TAPE_PRINT_PING").is_some() {
        println!("{body}");
    }
    assert_endpoint_fields(&body);
    assert_eq!(body["kind"], "startup");
    assert_eq!(body["tracks"], 2);
    assert_eq!(body["auto_download_tags"], 3);
    assert_eq!(body["previous_run_clean"], true);
    assert_eq!(body["display_scale"], 2.0);
    assert_eq!(body["platform"], std::env::consts::OS);
}

#[test]
fn a_daily_ping_says_nothing_of_the_last_run() {
    let body = serde_json::to_value(Ping::new(PingKind::Daily, library(), desktop())).unwrap();
    assert_eq!(body["kind"], "daily");
    assert!(body["previous_run_clean"].is_null());
}

#[test]
fn a_phone_sends_its_screen_density_but_no_graphics_card() {
    let phone = TelemetryClient {
        app_version: "1.0.0 (42)".to_owned(),
        os_version: Some("Android 16 (API 36)".to_owned()),
        display_scale: Some(4.),
        ..TelemetryClient::default()
    };
    let body = serde_json::to_value(Ping::new(PingKind::Startup, library(), phone)).unwrap();
    assert_endpoint_fields(&body);
    assert_eq!(body["display_scale"], 4.0);
    for name in ["previous_run_clean", "gpu", "gpu_driver", "gpu_software"] {
        assert!(body[name].is_null(), "{name}");
    }
}

#[test]
fn a_scale_the_endpoint_refuses_is_not_sent() {
    for scale in [0., -1., 17.] {
        let client = TelemetryClient {
            display_scale: Some(scale),
            ..desktop()
        };
        let body = serde_json::to_value(Ping::new(PingKind::Daily, library(), client)).unwrap();
        assert!(body["display_scale"].is_null());
    }
}

#[test]
fn long_text_is_cut_at_a_character() {
    assert_eq!(truncated("éééé".to_owned(), 2), "éé");
    assert_eq!(truncated("ab".to_owned(), 5), "ab");
}

#[test]
fn the_library_hash_is_sixteen_hex_digits_and_stable() {
    let library = LibraryId("9b1e1e0c-4d8a-4c55-9a64-3a1c4e2f0b7d".to_owned());
    let hash = library_hash(&library);
    assert_eq!(hash.len(), 16);
    assert!(hash.bytes().all(|byte| byte.is_ascii_hexdigit()));
    assert_eq!(hash, library_hash(&library));
    assert_ne!(hash, library_hash(&LibraryId("other".to_owned())));
}
