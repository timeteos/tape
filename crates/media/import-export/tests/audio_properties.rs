//! Technical details must work with content-addressed, extensionless files.
use std::path::Path;

#[test]
fn probes_extensionless_audio() {
    for name in [
        "sine.mp3",
        "sine.flac",
        "sine.wav",
        "sine.m4a",
        "sine.ogg",
        "sine.opus",
    ] {
        let source = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(name);
        let expected = tape_import_export::audio_properties(&source).expect(name);
        assert!(expected.sample_rate_hz.is_some(), "{name}");
        assert!(expected.bitrate_kbps.is_some(), "{name}");
        let copy = tempfile::NamedTempFile::new().unwrap();
        std::fs::copy(source, copy.path()).unwrap();
        assert_eq!(
            tape_import_export::audio_properties(copy.path()),
            Some(expected)
        );
    }
}

#[test]
fn unreadable_audio_has_no_properties() {
    let file = tempfile::NamedTempFile::new().unwrap();
    assert_eq!(tape_import_export::audio_properties(file.path()), None);
}
