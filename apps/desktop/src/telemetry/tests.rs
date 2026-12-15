use super::*;

fn library() -> Telemetry {
    Telemetry {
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

/// The fields `infra/ingest/telemetry/index.mjs` takes: it refuses any other.
const ENDPOINT_FIELDS: &[&str] = &[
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
    "cpu_cores",
    "memory_bytes",
    "gpu",
    "gpu_driver",
    "gpu_software",
    "display_scale",
];

#[test]
fn the_ping_is_one_flat_object_of_the_endpoint_s_fields() {
    let display = Display {
        gpu: Some("Some GPU".to_owned()),
        gpu_driver: Some("driver 1.0".to_owned()),
        gpu_software: Some(false),
        scale: 2.,
    };
    let body = serde_json::to_value(Ping::new(Kind::Startup, library(), Some(display))).unwrap();
    if std::env::var_os("TAPE_PRINT_PING").is_some() {
        println!("{body}");
    }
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
    assert_eq!(object["kind"], "startup");
    assert_eq!(object["tracks"], 2);
    assert_eq!(object["auto_download_tags"], 3);
    assert_eq!(object["display_scale"], 2.0);
    assert_eq!(object["platform"], std::env::consts::OS);
}

#[test]
fn a_daily_ping_without_a_window_says_nothing_of_the_last_run_or_the_screen() {
    let body = serde_json::to_value(Ping::new(Kind::Daily, library(), None)).unwrap();
    assert_eq!(body["kind"], "daily");
    assert!(body["previous_run_clean"].is_null());
    assert!(body["display_scale"].is_null());
    assert!(body["gpu"].is_null());
}

#[test]
fn a_run_that_did_not_quit_leaves_its_marker_for_the_next() {
    let dir = tempfile::tempdir().unwrap();
    let marker = dir.path().join(RUN_MARKER);
    // The first run, and a run after a normal quit, find no marker.
    assert!(begin_run(&marker));
    std::fs::remove_file(&marker).unwrap();
    assert!(begin_run(&marker));
    // A run that crashed left it.
    assert!(!begin_run(&marker));
}

#[test]
fn long_text_is_cut_at_a_character() {
    assert_eq!(truncated("éééé".to_owned(), 2), "éé");
    assert_eq!(truncated("ab".to_owned(), 5), "ab");
}
