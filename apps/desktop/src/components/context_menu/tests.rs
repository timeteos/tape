use super::*;
use gpui::point;
use tape_app::CollectionFiles;
use tape_core::{AlbumId, ArtistId, ArtistLink};

/// The entries as text: `-` a separator, `~` a disabled item.
fn lines(entries: &[Entry]) -> Vec<String> {
    entries
        .iter()
        .map(|entry| match entry {
            Entry::Separator => "-".to_owned(),
            Entry::Label(label) => format!("~{label}"),
            Entry::Item {
                label,
                enabled: false,
                ..
            } => format!("~{label}"),
            Entry::Item { label, .. } => label.to_string(),
        })
        .collect()
}

fn track_menu(ids: &[&str], playable: bool) -> TrackContextMenuContext {
    let tracks: Vec<TrackId> = ids.iter().map(|id| TrackId((*id).to_owned())).collect();
    TrackContextMenuContext {
        track_id: tracks[0].clone(),
        row_page: None,
        album_id: None,
        album_name: "Blue".to_owned(),
        artists: Vec::new(),
        track_title: "Sing".to_owned(),
        tracks,
        local: playable,
        playable,
        position: point(px(0.), px(0.)),
        download: None,
        removal: None,
        tracklist: None,
    }
}

#[test]
fn the_menu_of_one_track_ends_with_the_deletion() {
    let entries = track_entries(&track_menu(&["a"], true), true, true, true);
    assert_eq!(
        lines(&entries),
        [
            "Play next",
            "Add to queue",
            "-",
            "Tags…",
            "Edit metadata…",
            "-",
            "~Download",
            "~Remove from this device",
            "Export…",
            "Give to someone nearby",
            "-",
            "Delete from library…",
        ]
    );
    assert_eq!(
        entries.last(),
        Some(&Entry::item(
            "Delete from library…",
            true,
            MenuAction::DeleteTracks {
                scope: DownloadScope::Track(TrackId("a".to_owned())),
                name: "\"Sing\"".to_owned(),
            }
        ))
    );
    // Without a queue, "Add to queue" is omitted.
    assert_eq!(
        lines(&track_entries(&track_menu(&["a"], true), true, false, true))[..2],
        ["Play next", "-"]
    );
    // A remote track cannot be queued or exported.
    let remote = lines(&track_entries(&track_menu(&["a"], false), true, true, true));
    assert_eq!(remote[..3], ["~Play next", "~Add to queue", "-"]);
    assert!(remote.contains(&"~Export…".to_owned()));
}

#[test]
fn the_menu_of_a_tracklist_entry_removes_it_instead_of_queueing() {
    let mut menu = track_menu(&["a"], true);
    let entry = crate::root::TracklistMenuEntry {
        version: Default::default(),
        position: 4,
        removable: true,
    };
    menu.tracklist = Some(entry);
    let entries = track_entries(&menu, true, true, true);
    assert_eq!(lines(&entries)[..2], ["Remove from tracklist", "-"]);
    assert_eq!(
        entries[0],
        Entry::item(
            "Remove from tracklist",
            true,
            MenuAction::RemoveFromTracklist {
                version: Default::default(),
                position: 4,
            }
        )
    );
    // The current entry stays.
    menu.tracklist = Some(crate::root::TracklistMenuEntry {
        removable: false,
        ..entry
    });
    let current = lines(&track_entries(&menu, true, true, true));
    assert_eq!(current[0], "~Remove from tracklist");
    assert!(
        !current
            .iter()
            .any(|line| line.contains("queue") || line.contains("Play next"))
    );
}

#[test]
fn the_menu_of_a_selection_adds_to_a_tag_and_deletes_them_all() {
    let mut menu = track_menu(&["a", "b", "c"], true);
    let pending = track_entries(&menu, true, false, true);
    assert_eq!(
        lines(&pending),
        [
            "~3 tracks selected",
            "Add to tag…",
            "Edit 3 tracks…",
            "-",
            "~Download",
            "~Remove from this device",
            "~Export…",
            "~Give to someone nearby",
            "-",
            "Delete from library…",
        ]
    );
    menu.removal = Some(RemovalPlan {
        scope_tracks: 3,
        local_tracks: 2,
        ..RemovalPlan::default()
    });
    let entries = track_entries(&menu, true, false, true);
    assert!(lines(&entries).contains(&"Export…".to_owned()));
    let Some(Entry::Item { action, .. }) = entries.last() else {
        panic!("no last item");
    };
    assert_eq!(
        action,
        &MenuAction::DeleteTracks {
            scope: DownloadScope::Tracks(vec![
                TrackId("a".to_owned()),
                TrackId("b".to_owned()),
                TrackId("c".to_owned())
            ]),
            name: "3 tracks".to_owned(),
        }
    );
}

fn files(tracks: u32, local: u32) -> CollectionFiles {
    CollectionFiles {
        tracks,
        local,
        ..CollectionFiles::default()
    }
}

#[test]
fn the_menu_of_an_album_queues_tags_edits_downloads_and_deletes() {
    let menu = CollectionContextMenu {
        collections: Collections::Albums(vec![AlbumId("m".to_owned())]),
        name: "\"Moon Safari\"".to_owned(),
        title: Some("Moon Safari".to_owned()),
        files: Some(files(10, 4)),
        position: point(px(0.), px(0.)),
    };
    assert_eq!(
        lines(&collection_entries(&menu, true, true, true)),
        [
            "Play next",
            "Add to queue",
            "-",
            "Add to tag…",
            "Edit metadata…",
            "-",
            "Download",
            "Remove from this device",
            "Export…",
            "Give to someone nearby",
            "-",
            "Delete from library…",
        ]
    );
    // With no local tracks or queue, Play next, Remove and Export are disabled.
    let empty = CollectionContextMenu {
        files: Some(files(10, 0)),
        ..menu.clone()
    };
    assert_eq!(
        lines(&collection_entries(&empty, false, false, true))[..8],
        [
            "~Play next",
            "-",
            "Add to tag…",
            "Edit metadata…",
            "-",
            "Download",
            "~Remove from this device",
            "~Export…",
        ]
    );
}

#[test]
fn the_menu_of_selected_artists_acts_on_them_all() {
    let artists = vec![ArtistId("a".to_owned()), ArtistId("b".to_owned())];
    let menu = CollectionContextMenu {
        collections: Collections::Artists(artists.clone()),
        name: "2 artists".to_owned(),
        title: None,
        files: None,
        position: point(px(0.), px(0.)),
    };
    let entries = collection_entries(&menu, true, false, true);
    assert_eq!(
        lines(&entries),
        [
            "~2 artists selected",
            "Play next",
            "-",
            "Add to tag…",
            "Edit 2 artists…",
            "-",
            "Download",
            "Remove from this device",
            "Export…",
            "Give to someone nearby",
            "-",
            "Delete from library…",
        ]
    );
    assert!(entries.contains(&Entry::item(
        "Delete from library…",
        true,
        MenuAction::DeleteTracks {
            scope: DownloadScope::Artists(artists),
            name: "2 artists".to_owned(),
        },
    )));
}

#[test]
fn the_menu_of_one_artist_renames_it_unless_it_is_the_unknown_artist() {
    let menu = |id: &str, title: &str| CollectionContextMenu {
        collections: Collections::Artists(vec![ArtistId(id.to_owned())]),
        name: format!("\"{title}\""),
        title: Some(title.to_owned()),
        files: Some(files(3, 3)),
        position: point(px(0.), px(0.)),
    };
    let entries = collection_entries(&menu("artist:Air", "Air"), true, true, true);
    assert_eq!(
        lines(&entries)[3..6],
        ["Add to tag…", "Edit metadata…", "Rename artist…"]
    );
    assert!(entries.contains(&Entry::item(
        "Rename artist…",
        true,
        MenuAction::RenameArtist(ArtistId("artist:Air".to_owned()), "Air".to_owned()),
    )));
    let unknown = collection_entries(&menu("unknown-artist", "Unknown artist"), true, true, true);
    assert!(!lines(&unknown).contains(&"Rename artist…".to_owned()));
}

#[test]
fn the_menu_of_a_tag_ends_with_its_deletion() {
    let menu = TagContextMenu {
        tag: TagViewModel {
            id: TagId("g".to_owned()),
            name: "jazz".to_owned(),
            description: None,
            artwork: None,
            files: files(2, 2),
        },
        position: point(px(0.), px(0.)),
    };
    let entries = tag_entries(&menu, true, true, true);
    assert_eq!(
        lines(&entries),
        [
            "Play next",
            "Add to queue",
            "-",
            "~Download tag",
            "Remove from this device",
            "Export tag…",
            "Give to someone nearby",
            "-",
            "Delete tag…",
        ]
    );
    assert_eq!(
        lines(&tag_entries(&menu, true, false, true))[..3],
        ["Play next", "-", "~Download tag"]
    );
    assert!(entries.contains(&Entry::item(
        "Export tag…",
        true,
        MenuAction::Export(ExportScope::Tag(TagId("g".to_owned()))),
    )));
    // No track on this device: exported for its picture, once that is here.
    let mut remote_tag = menu.clone();
    remote_tag.tag.files = files(2, 0);
    assert!(
        lines(&tag_entries(&remote_tag, true, true, true)).contains(&"~Export tag…".to_owned())
    );
    // A picture alone can be exported, not shared.
    remote_tag.tag.artwork = Some(tape_app::Artwork {
        thumbnails: Vec::new(),
        original: Some("tag.avif".into()),
        size: tape_app::ImageSize {
            width: 1,
            height: 1,
        },
    });
    let picture_only = lines(&tag_entries(&remote_tag, true, true, true));
    assert!(picture_only.contains(&"Export tag…".to_owned()));
    assert!(picture_only.contains(&"~Give to someone nearby".to_owned()));
    assert!(entries.contains(&Entry::item(
        "Give to someone nearby",
        true,
        MenuAction::Share(ExportScope::Tag(TagId("g".to_owned()))),
    )));
    let Some(Entry::Item { action, .. }) = entries.last() else {
        panic!("no last item");
    };
    assert_eq!(
        action,
        &MenuAction::DeleteTag {
            tag_id: TagId("g".to_owned()),
            name: "\"jazz\"".to_owned(),
        }
    );
}

#[test]
fn one_track_alone_is_its_own_scope() {
    let id = |text: &str| TrackId(text.to_owned());
    assert_eq!(tracks_scope(&[id("a")]), DownloadScope::Track(id("a")));
    assert_eq!(
        tracks_scope(&[id("a"), id("b")]),
        DownloadScope::Tracks(vec![id("a"), id("b")])
    );
}

#[test]
fn the_entries_count_and_weigh_the_tracks() {
    assert_eq!(download_entry(None), ("Download".to_owned(), false));
    let plan = DownloadPlan {
        tracks: 2,
        bytes: 9_100_000,
        sources: Vec::new(),
        free_bytes: None,
    };
    assert_eq!(
        download_entry(Some(&plan)),
        ("Download 2 tracks · 9.1 MB".to_owned(), true)
    );
    let nothing = RemovalPlan::default();
    assert_eq!(
        removal_entry(Some(&nothing)),
        ("Remove from this device".to_owned(), false)
    );
    let removal = RemovalPlan {
        tracks: 3,
        ..RemovalPlan::default()
    };
    assert_eq!(
        removal_entry(Some(&removal)),
        ("Remove from this device (3)".to_owned(), true)
    );
}

#[test]
fn track_navigation_skips_the_rows_current_detail() {
    let mut menu = track_menu(&["a"], true);
    let album = Page::Album(AlbumId::from("album"));
    let artist = Page::Artist(ArtistId::from("artist"));
    menu.album_id = Some(AlbumId::from("album"));
    menu.artists = vec![ArtistLink {
        id: ArtistId::from("artist"),
        name: "Joni".to_owned(),
    }];

    let entries = track_entries(&menu, true, false, true);
    assert_eq!(
        lines(&entries)[..6],
        ["Play next", "-", "Go to album", "Go to Joni", "-", "Tags…"]
    );
    for page in [album.clone(), artist.clone()] {
        menu.row_page = Some(page.clone());
        let entries = track_entries(&menu, true, false, true);
        assert_eq!(
            entries.contains(&Entry::item(
                "Go to album",
                true,
                MenuAction::OpenDetail(album.clone(), "Blue".to_owned())
            )),
            page != album
        );
        assert_eq!(
            entries.contains(&Entry::item(
                "Go to Joni",
                true,
                MenuAction::OpenDetail(artist.clone(), "Joni".to_owned())
            )),
            page != artist
        );
    }
}

#[test]
fn remote_playback_and_local_export_are_independent() {
    let mut menu = track_menu(&["a"], true);
    menu.local = false;
    let labels = lines(&track_entries(&menu, true, true, true));
    assert!(labels.contains(&"Play next".to_owned()));
    assert!(labels.contains(&"~Export…".to_owned()));
    assert!(labels.contains(&"~Give to someone nearby".to_owned()));
    menu.local = true;
    menu.playable = false;
    let labels = lines(&track_entries(&menu, true, true, true));
    assert!(labels.contains(&"~Play next".to_owned()));
    assert!(labels.contains(&"Export…".to_owned()));
}
