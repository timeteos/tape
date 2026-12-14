use std::fs;
use tape_import_export::{read_playlist, scan};

#[test]
fn playlists_support_bom_crlf_headers_unicode_and_local_paths() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("#été.mp3"), b"audio").unwrap();
    fs::write(dir.path().join("second.flac"), b"audio").unwrap();
    let playlist = dir.path().join("Renamed (2).M3U8");
    fs::write(&playlist, "\u{feff}#EXTM3U\r\n#PLAYLIST:été #1\r\n#EXTINF:1,Title\r\n./#été.mp3\r\nsecond.flac\r\n./#été.mp3\r\nhttps://example.org/audio.mp3\r\nmissing.mp3\r\ncycle.m3u\r\n").unwrap();
    let parsed = read_playlist(&playlist).unwrap();
    assert_eq!(parsed.name, "été #1");
    let plan = scan(&[playlist]).unwrap();
    assert_eq!(plan.sources.len(), 2);
    assert_eq!(plan.playlists.len(), 1);
    assert_eq!(
        plan.playlists[0].tracks,
        vec![
            dir.path().join("#été.mp3").canonicalize().unwrap(),
            dir.path().join("second.flac").canonicalize().unwrap(),
            dir.path().join("#été.mp3").canonicalize().unwrap(),
        ]
    );
    assert_eq!(plan.problems.len(), 3);
    assert!(
        plan.problems
            .iter()
            .any(|(_, problem)| problem.contains("Only local"))
    );
    assert!(
        plan.problems
            .iter()
            .any(|(_, problem)| problem.contains("Nested"))
    );
}

#[test]
fn empty_names_fall_back_to_filename_and_bad_playlists_do_not_hide_audio() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("Empty.m3u"), "#EXTM3U\n").unwrap();
    fs::write(dir.path().join("bad.m3u8"), [0xff, 0xfe]).unwrap();
    fs::write(dir.path().join("sound.mp3"), b"audio").unwrap();
    let plan = scan(&[dir.path().to_path_buf()]).unwrap();
    assert_eq!(plan.sources.len(), 1);
    assert_eq!(plan.playlists.len(), 1);
    assert_eq!(plan.playlists[0].name, "Empty");
    assert!(plan.playlists[0].tracks.is_empty());
    assert_eq!(plan.problems.len(), 1);
    let huge = dir.path().join("huge.m3u");
    fs::write(&huge, vec![b'a'; 8 * 1024 * 1024 + 1]).unwrap();
    assert!(read_playlist(&huge).is_err());
}

#[test]
fn playlist_header_preserves_the_original_tag_name() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("renamed.m3u8");
    fs::write(&path, "#EXTM3U\n#PLAYLIST:  original name  \n").unwrap();
    assert_eq!(read_playlist(&path).unwrap().name, "  original name  ");
}

#[test]
fn playlist_names_are_cut_to_the_longest_tag_name() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("long.m3u8");
    fs::write(&path, format!("#EXTM3U\n#PLAYLIST:{}\n", "é".repeat(70))).unwrap();
    assert_eq!(read_playlist(&path).unwrap().name, "é".repeat(64));
}

#[test]
fn standalone_playlist_adds_only_referenced_audio_with_the_parent_cover() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("one.mp3"), b"audio").unwrap();
    fs::write(dir.path().join("two.mp3"), b"audio").unwrap();
    fs::write(dir.path().join("unreferenced.mp3"), b"audio").unwrap();
    fs::write(dir.path().join("cover.jpg"), b"image").unwrap();
    let playlist = dir.path().join("Two.m3u8");
    fs::write(&playlist, "one.mp3\ntwo.mp3\n").unwrap();
    let plan = scan(&[playlist]).unwrap();
    assert_eq!(plan.sources.len(), 2);
    let cover = dir.path().join("cover.jpg").canonicalize().unwrap();
    assert!(
        plan.sources
            .iter()
            .all(|source| source.folder_cover.as_ref() == Some(&cover))
    );
    assert!(
        plan.sources
            .iter()
            .all(|source| source.path.file_name().unwrap() != "unreferenced.mp3")
    );
}

#[test]
fn a_playlist_entry_of_an_unsupported_format_is_told_once_with_the_others() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("one.mp3"), b"audio").unwrap();
    fs::write(dir.path().join("two.opus"), b"audio").unwrap();
    fs::write(
        dir.path().join("List.m3u8"),
        "one.mp3\ntwo.opus\nmissing.wma\n",
    )
    .unwrap();
    // The folder, whose listing finds two.opus too.
    let plan = scan(&[dir.path().to_path_buf()]).unwrap();
    let two = dir.path().join("two.opus").canonicalize().unwrap();
    assert_eq!(plan.unsupported, [(two.clone(), "Opus")]);
    assert_eq!(plan.playlists[0].tracks.len(), 1);
    // A missing file stays a problem of the playlist.
    assert_eq!(plan.problems.len(), 1);
    assert!(plan.problems[0].1.starts_with("missing.wma"));
    // The playlist alone: its entry is found through it.
    let plan = scan(&[dir.path().join("List.m3u8")]).unwrap();
    assert_eq!(plan.unsupported, [(two, "Opus")]);
}
