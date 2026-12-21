//! Technical details must work with content-addressed, extensionless files.
use std::path::Path;

#[test]
fn probes_extensionless_audio() {
    for (name, codec) in [
        ("sine.mp3", "MP3"),
        ("sine.flac", "FLAC"),
        ("sine.wav", "PCM"),
        ("sine.m4a", "AAC"),
        ("sine-alac.m4a", "ALAC"),
    ] {
        let source = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(name);
        let expected = tape_import_export::audio_properties(&source).expect(name);
        assert_eq!(expected.codec, Some(codec), "{name}");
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
