use super::*;
/// A scan without cover files on the device.
fn scan(tracks: &[Track]) -> CareReport {
    super::scan(tracks, &BTreeMap::new())
}
fn track(id: u64, title: &str, artist: &str, duration: u32, blob: u8) -> Track {
    Track {
        id: tape_core::TrackId(format!("0000000000000001-{id}")),
        blob_id: tape_core::BlobId([blob; 32]),
        size_bytes: 100,
        duration_seconds: duration,
        title: title.into(),
        artists: tape_core::TrackArtists::one(artist),
        album_id: tape_core::AlbumId(format!("{artist}\0album")),
        album: None,
        album_artist: None,
        album_artist_sort_name: None,
        track_number: None,
        disc_number: None,
        year: None,
        lyrics: None,
        timed_lyrics: None,
        cover_art: None,
        cover_art_size_bytes: None,
        listen_count: 0,
        loudness: None,
        elo: None,
    }
}
#[test]
fn exact_duplicates_ignore_metadata_and_similar_tracks_require_close_durations() {
    let ts = vec![
        track(1, "A", "X", 180, 1),
        track(2, "Different", "Y", 180, 1),
        track(3, "A", "X", 200, 2),
    ];
    let report = scan(&ts);
    let duplicates: Vec<_> = report
        .findings
        .iter()
        .filter(|f| f.kind == FindingKind::Duplicates)
        .collect();
    assert_eq!(duplicates.len(), 1);
    assert!(duplicates[0].exact);
    assert_eq!(duplicates[0].tracks.len(), 2);
}
#[test]
fn duration_windows_do_not_chain_and_never_join_live_versions() {
    let ts = vec![
        track(1, "A", "X", 100, 1),
        track(2, "a", "x", 102, 2),
        track(3, "A", "X", 104, 3),
        track(4, "A (Live)", "X", 101, 4),
    ];
    let report = scan(&ts);
    let duplicates: Vec<_> = report
        .findings
        .iter()
        .filter(|f| f.kind == FindingKind::Duplicates)
        .collect();
    assert_eq!(duplicates.len(), 1);
    assert_eq!(duplicates[0].tracks.len(), 2);
    assert!(!duplicates[0].exact);
}
#[test]
fn the_same_song_on_another_album_is_not_a_duplicate() {
    let on = |mut t: Track, album: &str| {
        t.album = Some(album.into());
        t
    };
    let ts = vec![
        on(track(1, "A", "X", 180, 1), "Album"),
        on(track(2, "A", "X", 180, 1), "Best Of"),
        on(track(3, "A", "X", 181, 2), "Album"),
        on(track(4, "A", "X", 180, 3), "Best Of"),
    ];
    let report = scan(&ts);
    let mut groups: Vec<_> = report
        .findings
        .iter()
        .filter(|f| f.kind == FindingKind::Duplicates)
        .map(|f| f.tracks.clone())
        .collect();
    groups.sort();
    assert_eq!(
        groups,
        [
            [ts[0].id.clone(), ts[2].id.clone()],
            [ts[1].id.clone(), ts[3].id.clone()]
        ]
    );
}
#[test]
fn covers_under_500_pixels_on_a_side_are_low_resolution() {
    let mut small = track(1, "A", "X", 180, 1);
    let mut wide = track(2, "B", "X", 180, 2);
    let mut sharp = track(3, "C", "X", 180, 3);
    small.cover_art = Some(tape_core::BlobId([10; 32]));
    wide.cover_art = Some(tape_core::BlobId([11; 32]));
    sharp.cover_art = Some(tape_core::BlobId([12; 32]));
    let covers = BTreeMap::from([
        (tape_core::BlobId([10; 32]), (300, 300)),
        (tape_core::BlobId([11; 32]), (1200, 400)),
        (tape_core::BlobId([12; 32]), (500, 500)),
    ]);
    let report = super::scan(&[small.clone(), wide.clone(), sharp], &covers);
    let low: Vec<_> = report
        .findings
        .iter()
        .filter(|f| f.kind == FindingKind::LowResCover)
        .map(|f| (f.tracks.clone(), f.reason.as_str()))
        .collect();
    assert_eq!(low.len(), 2);
    assert!(low.contains(&(
        vec![small.id],
        "Low-resolution cover: 300 × 300 px · 1 track"
    )));
    assert!(low.contains(&(
        vec![wide.id],
        "Low-resolution cover: 1200 × 400 px · 1 track"
    )));
}
#[test]
fn title_rules_preserve_current_values_for_cas_and_do_not_override_number() {
    let mut t = track(1, "X - 01 Song", "X", 100, 1);
    let report = scan(&[t.clone()]);
    let f = report
        .findings
        .iter()
        .find(|f| f.kind == FindingKind::TitleNoise)
        .unwrap();
    let fix = fix_of(f);
    assert_eq!(fix.action, "Clean 1 titles");
    assert!(fix.input.is_none());
    assert_eq!(fix.changes.len(), 2);
    assert_eq!(fix.changes[0].before, V::Title(t.title.clone()));
    assert_eq!(fix.changes[0].after, V::Title("Song".into()));
    t.title = "01 Song".into();
    t.track_number = Some(3);
    assert!(!scan(&[t]).findings.iter().any(is_title));
}
#[test]
fn credits_flag_a_split_compilation_but_not_albums_that_share_a_name() {
    let on = |id, artist, number, year| {
        let mut t = track(id, &format!("Song {id}"), artist, 180, id as u8);
        t.album = Some("Greatest Hits".into());
        t.track_number = Some(number);
        t.year = Some(year);
        t
    };
    let credits = |ts: &[Track]| {
        scan(ts)
            .findings
            .into_iter()
            .filter(|f| f.key.starts_with("credits:"))
            .count()
    };
    // One compilation, no album artist: one album per artist in the catalog.
    assert_eq!(credits(&[on(1, "A", 1, 1990), on(2, "B", 2, 1990)]), 1);
    let split = of_kind(
        &[on(1, "A", 1, 1990), on(2, "B", 2, 1990)],
        FindingKind::SplitAlbum,
    );
    let fix = fix_of(&split[0]);
    assert_eq!(fix.action, "Set album artist");
    let input = fix.input.as_ref().unwrap();
    assert_eq!(input.label, "Album artist");
    assert_eq!(input.value, "Various Artists");
    assert_eq!(input.edits.len(), 2);
    // Two artists' own "Greatest Hits": both have a track 1.
    assert_eq!(credits(&[on(1, "A", 1, 1990), on(2, "B", 1, 1990)]), 0);
    // Or they came out in different years.
    assert_eq!(credits(&[on(1, "A", 1, 1990), on(2, "B", 2, 2001)]), 0);
}

#[test]
fn sort_names_span_albums_and_only_fill_missing_credit_fields() {
    let mut first = track(1, "A", "Nina Simone", 180, 1);
    first.album_artist = Some("Nina Simone".into());
    first.album_artist_sort_name = Some("Simone, Nina".into());
    let mut second = track(2, "B", "Another Singer", 180, 2);
    second.album_artist = Some("Nina Simone".into());
    let report = scan(&[first.clone(), second.clone()]);
    let finding = report
        .findings
        .iter()
        .find(|finding| finding.kind == FindingKind::ArtistSort && finding.subject == "Nina Simone")
        .unwrap();
    let fix = fix_of(finding);
    let input = fix.input.as_ref().unwrap();
    assert_eq!(fix.action, "Set sort name");
    assert_eq!(input.label, "Sort name");
    assert_eq!(input.value, "Simone, Nina");
    assert_eq!(
        input.hint.as_deref(),
        Some("Only changes the A–Z order; the name shown stays “Nina Simone”.")
    );
    // The guards write nothing unless the credit changed since the scan.
    assert!(fix.changes.iter().all(|edit| edit.before == edit.after));
    let edits: Vec<_> = input.edits.iter().collect();
    assert_eq!(finding.tracks.len(), 2);
    assert_eq!(edits.len(), 2);
    assert_eq!(edits[0].track, first.id);
    let mut sorted = first.artists.clone();
    sorted.set_sort_name("Nina Simone", Some("Simone, Nina".into()));
    assert_eq!(edits[0].after, V::Artists(sorted));
    assert_eq!(edits[1].track, second.id);
    assert_eq!(
        edits[1].after,
        V::AlbumArtistSortName(Some("Simone, Nina".into()))
    );
}

#[test]
fn shared_title_phrase_and_numbers_are_reviewed_per_track() {
    let mut first = track(1, "01 – Été [Radio Session]", "Band", 180, 1);
    let mut second = track(2, "Hiver [RADIO  SESSION] - 02", "Band", 180, 2);
    first.album = Some("Seasons".into());
    second.album = first.album.clone();
    second.track_number = Some(2);
    let report = scan(&[first, second]);
    let findings: Vec<_> = report.findings.iter().filter(|f| is_title(f)).collect();
    assert_eq!(findings.len(), 1);
    let titles: Vec<_> = findings
        .iter()
        .flat_map(|f| f.fix.iter().flat_map(|fix| &fix.changes))
        .filter_map(|edit| match &edit.after {
            V::Title(title) => Some(title.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(titles, ["Été", "Hiver"]);
    let changes = &fix_of(findings[0]).changes;
    assert!(
        changes.iter().any(
            |edit| edit.before == V::TrackNumber(None) && edit.after == V::TrackNumber(Some(1))
        )
    );
    assert!(
        changes
            .iter()
            .any(|edit| edit.before == V::TrackNumber(Some(2)) && edit.after == edit.before)
    );
}

#[test]
fn identical_titles_and_partial_words_do_not_create_shared_suggestions() {
    for (a, b, album) in [
        ("Blue Moon", "Blue Moon", "Seasons"),
        ("Moonlight", "Moonrise", "Moon"),
    ] {
        let mut first = track(1, a, "Band", 180, 1);
        let mut second = track(2, b, "Band", 180, 2);
        first.album = Some(album.into());
        second.album = first.album.clone();
        assert!(scan(&[first, second]).findings.iter().all(|f| !is_title(f)));
    }
}

#[test]
fn number_patterns_preserve_existing_positions() {
    let mut first = track(1, "01_Hello", "Band", 180, 1);
    let mut second = track(2, "02. Goodbye", "Band", 180, 2);
    first.album = Some("Greetings".into());
    second.album = first.album.clone();
    first.track_number = Some(1);
    second.track_number = Some(2);

    let report = scan(&[first, second]);
    let writes: Vec<_> = report
        .findings
        .iter()
        .flat_map(|f| f.fix.iter().flat_map(|fix| &fix.changes))
        .filter(|edit| edit.before != edit.after)
        .collect();
    assert_eq!(writes.len(), 2);
    assert_eq!(writes[0].after, V::Title("Hello".into()));
    assert_eq!(writes[1].after, V::Title("Goodbye".into()));
}

#[test]
fn a_time_at_the_start_of_a_title_is_not_a_track_number() {
    let mut first = track(1, "10:15 Saturday Night", "The Cure", 180, 1);
    let mut second = track(2, "Killing an Arab", "The Cure", 180, 2);
    first.album = Some("Rarities".into());
    second.album = first.album.clone();
    first.track_number = Some(10);
    let report = scan(&[first, second]);
    assert!(
        !report
            .findings
            .iter()
            .any(|f| matches!(f.kind, FindingKind::TitleNoise | FindingKind::TitleFields))
    );
}

#[test]
fn album_names_stay_in_titles_even_when_shared_or_delimited() {
    for (album, titles) in [
        ("Seasons", ["Sunrise – Seasons – Live", "Seasons / Sunset"]),
        ("4 Seasons", ["4 Seasons - Winter", "4 Seasons - Spring"]),
    ] {
        let tracks = [
            on_album(track(1, titles[0], "Band", 180, 1), album),
            on_album(track(2, titles[1], "Band", 180, 2), album),
        ];
        assert!(!scan(&tracks).findings.iter().any(is_title));
    }
}

#[test]
fn missing_album_year_finding_targets_only_undated_tracks() {
    let mut first = track(1, "A", "Band", 180, 1);
    let mut second = track(2, "B", "Band", 180, 2);
    first.album = Some("Album".into());
    second.album = first.album.clone();
    second.year = Some(1999);
    let missing_id = first.id.clone();
    let report = scan(&[first, second]);
    let finding = report
        .findings
        .iter()
        .find(|f| f.kind == FindingKind::MissingYear)
        .unwrap();
    assert_eq!(finding.tracks, [missing_id]);
    let fix = fix_of(finding);
    assert_eq!(fix.action, "Set year");
    let input = fix.input.as_ref().unwrap();
    assert_eq!((input.label.as_str(), input.value.as_str()), ("Year", ""));
    assert_eq!(input.edits.len(), 1);
    assert_eq!(input.edits[0].field, F::Year);
    assert_eq!(input.edits[0].after, V::Year(None));
}

#[test]
fn missing_album_finding_asks_for_an_album_name() {
    let report = scan(&[track(1, "A", "Band", 180, 1), track(2, "B", "Band", 180, 2)]);
    let finding = report
        .findings
        .iter()
        .find(|f| f.kind == FindingKind::MissingInfo)
        .unwrap();
    let fix = fix_of(finding);
    assert_eq!(fix.action, "Set album");
    let input = fix.input.as_ref().unwrap();
    assert_eq!(input.label, "Album name");
    assert!(input.edits.iter().all(|e| e.field == F::Album));
    assert_eq!(input.edits.len(), 2);
}

#[test]
fn missing_track_number_finding_targets_only_unnumbered_tracks() {
    let mut first = track(1, "Angel", "Massive Attack", 180, 1);
    let mut second = track(2, "Teardrop", "Massive Attack", 180, 2);
    first.album = Some("Mezzanine".into());
    second.album = first.album.clone();
    second.track_number = Some(3);
    let missing_id = first.id.clone();
    let report = scan(&[first, second]);
    let finding = report
        .findings
        .iter()
        .find(|f| f.kind == FindingKind::MissingTrackNumber)
        .unwrap();
    assert_eq!(finding.tracks, [missing_id]);
}

#[test]
fn leaves_title_tracks_versions_and_composition_names_intact() {
    for (album, titles) in [
        (
            "Purple Rain",
            ["Purple Rain - 2015 Remaster", "Let's Go Crazy"],
        ),
        ("Song", ["Song - Radio Edit", "Song - Extended Mix"]),
        (
            "Suites",
            [
                "Cello Suite No. 1 in G Major",
                "Cello Suite No. 2 in D Minor",
            ],
        ),
        ("Record", ["99 Problems", "20 Questions"]),
    ] {
        let tracks: Vec<_> = titles
            .iter()
            .enumerate()
            .map(|(n, title)| {
                let mut t = track(n as u64, title, "Band", 180, n as u8);
                t.album = Some(album.into());
                t
            })
            .collect();
        assert!(
            scan(&tracks).findings.iter().all(|f| !is_title(f)),
            "{album}"
        );
    }
}

fn fix_of(finding: &Finding) -> &Fix {
    finding.fix.as_ref().unwrap()
}

fn is_title(f: &Finding) -> bool {
    matches!(f.kind, FindingKind::TitleNoise | FindingKind::TitleFields)
}

fn of_kind(tracks: &[Track], kind: FindingKind) -> Vec<Finding> {
    scan(tracks)
        .findings
        .into_iter()
        .filter(|f| f.kind == kind)
        .collect()
}

fn on_album(mut t: Track, album: &str) -> Track {
    t.album = Some(album.into());
    t
}

#[test]
fn title_fields_fill_album_and_number_from_file_name_titles() {
    let titles = [
        "Georges Brassens - CD01 - La mauvaise réputation - 02 - Le fossoyeur",
        "Georges Brassens - CD01 - La mauvaise réputation - 01 - Titre",
        "Georges Brassens - CD02 - Les amoureux des bancs publics - 01 - Les amoureux des bancs publics",
    ];
    let tracks: Vec<_> = titles
        .iter()
        .enumerate()
        .map(|(n, title)| {
            let mut t = track(n as u64, title, "Georges Brassens", 180, n as u8);
            t.album_artist = Some("Brassens, Georges".into());
            t
        })
        .collect();
    let findings = of_kind(&tracks, FindingKind::TitleFields);
    assert_eq!(findings.len(), 1);
    assert!(of_kind(&tracks, FindingKind::TitleNoise).is_empty());
    let edits: Vec<_> = fix_of(&findings[0])
        .changes
        .iter()
        .filter(|e| e.track == tracks[0].id)
        .map(|e| (e.field, e.after.clone()))
        .collect();
    assert_eq!(
        edits,
        [
            (F::Title, V::Title("Le fossoyeur".into())),
            (F::Album, V::Album(Some("La mauvaise réputation".into()))),
            (F::TrackNumber, V::TrackNumber(Some(2))),
        ]
    );
}

#[test]
fn title_fields_fill_track_numbers_around_an_artist_credit() {
    let tracks: Vec<_> = [
        "01 - U2 - Sunday Bloody Sunday",
        "10 - U2 - '40'",
        "04 - U2 - Like a Song...",
    ]
    .iter()
    .enumerate()
    .map(|(n, title)| on_album(track(n as u64, title, "U2", 180, n as u8), "War"))
    .collect();
    let findings = of_kind(&tracks, FindingKind::TitleFields);
    let after: Vec<_> = fix_of(&findings[0])
        .changes
        .iter()
        .map(|e| e.after.clone())
        .collect();
    assert_eq!(
        after,
        [
            V::Title("Sunday Bloody Sunday".into()),
            V::TrackNumber(Some(1)),
            V::Title("'40'".into()),
            V::TrackNumber(Some(10)),
            V::Title("Like a Song...".into()),
            V::TrackNumber(Some(4)),
        ]
    );
}

#[test]
fn title_fields_ignore_classical_titles() {
    let tracks: Vec<_> = [
        "Le Carnaval des Animaux - Personnages à longues oreilles - Le coucou au fond des bois",
        "Le Carnaval des Animaux - Fossiles",
        "Sonatine bureaucratique: Allegro - Andante - Vivace",
    ]
    .iter()
    .enumerate()
    .map(|(n, title)| {
        on_album(
            track(n as u64, title, "Saint-Saëns", 180, n as u8),
            "Best of Saint-Saëns",
        )
    })
    .collect();
    assert!(of_kind(&tracks, FindingKind::TitleFields).is_empty());
}

#[test]
fn a_shared_version_label_is_stripped_in_one_finding_per_album() {
    let tracks: Vec<_> = [
        "Animal I Have Become (Main Version)",
        "Pain (Main Version)",
        "Never Too Late (Main Version)",
    ]
    .iter()
    .enumerate()
    .map(|(n, title)| {
        on_album(
            track(n as u64, title, "Three Days Grace", 180, n as u8),
            "One-X",
        )
    })
    .collect();
    let findings = of_kind(&tracks, FindingKind::TitleNoise);
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].tracks.len(), 3);
    let titles: Vec<_> = fix_of(&findings[0])
        .changes
        .iter()
        .map(|e| e.after.clone())
        .collect();
    assert_eq!(
        titles,
        [
            V::Title("Animal I Have Become".into()),
            V::Title("Pain".into()),
            V::Title("Never Too Late".into()),
        ]
    );
}

#[test]
fn similar_names_ignore_case_accents_ampersands_and_name_order() {
    for (a, b) in [
        ("Flunk", "flunk"),
        ("Beyonce", "Beyoncé"),
        ("Simon & Garfunkel", "Simon and Garfunkel"),
    ] {
        let tracks = [track(1, "A", a, 180, 1), track(2, "B", b, 180, 2)];
        let findings = of_kind(&tracks, FindingKind::SimilarNames);
        assert_eq!(findings.len(), 1, "{a}");
        assert_eq!(findings[0].tracks.len(), 2);
    }
}

#[test]
fn similar_names_rank_spellings_by_tracks_and_set_inverted_sort_names() {
    let tracks = [
        track(1, "A", "Georges Brassens", 180, 1),
        track(2, "B", "Brassens, Georges", 180, 2),
    ];
    let findings = of_kind(&tracks, FindingKind::SimilarNames);
    assert_eq!(findings.len(), 1);
    // Equal counts: the "Last, First" spelling is not the suggested choice.
    assert_eq!(findings[0].subject, "Georges Brassens / Brassens, Georges");
    let fix = fix_of(&findings[0]);
    assert_eq!(fix.action, "Rename artist");
    let input = fix.input.as_ref().unwrap();
    assert_eq!(input.value, "Georges Brassens");
    assert_eq!(
        input.hint.as_deref(),
        Some("“Brassens, Georges” is kept as the sort name.")
    );
    // The renamed track keeps the old spelling as its artist's sort name.
    let edit = input
        .edits
        .iter()
        .find(|e| e.track == tracks[1].id)
        .unwrap();
    let mut renamed = tape_core::TrackArtists::one("Georges Brassens");
    renamed.set_sort_name("Georges Brassens", Some("Brassens, Georges".into()));
    assert_eq!(edit.after, V::Artists(renamed.clone()));
    // Typing another name writes it with the same sort name.
    assert_eq!(
        input.artists_value(1, "Brassens"),
        Some(V::Artists({
            let mut typed = tape_core::TrackArtists::one("Brassens");
            typed.set_sort_name("Brassens", Some("Brassens, Georges".into()));
            typed
        }))
    );
    let mut many = vec![
        track(3, "C", "Flunk", 180, 3),
        track(4, "D", "Flunk", 180, 4),
    ];
    many.push(track(5, "E", "flunk", 180, 5));
    let findings = of_kind(&many, FindingKind::SimilarNames);
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].subject, "Flunk / flunk");
    assert_eq!(findings[0].reason, "One artist spelled 2 ways");
    assert_eq!(findings[0].tracks.len(), 3);
    assert_eq!(fix_of(&findings[0]).input.as_ref().unwrap().value, "Flunk");
    assert!(fix_of(&findings[0]).changes.is_empty());
}

#[test]
fn similar_names_give_one_finding_per_name_to_choose_a_spelling() {
    let mut tracks: Vec<_> = (0..86)
        .map(|n| track(n, "A", "Bring Me the Horizon", 180, 1))
        .collect();
    tracks.extend((100..116).map(|n| track(n, "B", "Bring Me The Horizon", 180, 2)));
    tracks.push(track(200, "C", "BRING ME THE HORIZON", 180, 3));
    let findings = of_kind(&tracks, FindingKind::SimilarNames);
    assert_eq!(findings.len(), 1);
    let finding = &findings[0];
    assert_eq!(
        finding.subject,
        "Bring Me the Horizon / Bring Me The Horizon / BRING ME THE HORIZON"
    );
    assert_eq!(finding.tracks.len(), 103);
    let fix = fix_of(finding);
    assert_eq!(fix.action, "Rename artist");
    let input = fix.input.as_ref().unwrap();
    assert_eq!(input.label, "Artist name");
    assert_eq!(input.value, "Bring Me the Horizon");
    assert_eq!(
        input.suggestions,
        [
            ("Bring Me the Horizon".to_owned(), 86),
            ("Bring Me The Horizon".to_owned(), 16),
            ("BRING ME THE HORIZON".to_owned(), 1),
        ]
    );
    // Every use: whichever spelling is chosen, the others are renamed to it.
    assert_eq!(input.edits.len(), 103);
}

#[test]
fn similar_album_names_are_only_grouped_within_one_artist() {
    let different = [
        on_album(track(1, "A", "A", 180, 1), "Greatest Hits"),
        on_album(track(2, "B", "B", 180, 2), "greatest hits"),
    ];
    assert!(of_kind(&different, FindingKind::SimilarNames).is_empty());
    let same = [
        on_album(track(1, "A", "A", 180, 1), "Greatest Hits"),
        on_album(track(2, "B", "A", 180, 2), "greatest hits"),
    ];
    assert_eq!(of_kind(&same, FindingKind::SimilarNames).len(), 1);
}

#[test]
fn a_comma_in_both_spellings_sets_no_sort_name() {
    let tracks = [
        track(1, "A", "Tyler, The Creator", 180, 1),
        track(2, "B", "Tyler, The Creator", 180, 2),
        track(3, "C", "Tyler, the Creator", 180, 3),
    ];
    let findings = of_kind(&tracks, FindingKind::SimilarNames);
    assert_eq!(findings.len(), 1);
    let fix = fix_of(&findings[0]);
    assert_eq!(fix.input.as_ref().unwrap().value, "Tyler, The Creator");
    assert!(fix.changes.is_empty());
    assert_eq!(fix.input.as_ref().unwrap().hint, None);
}

#[test]
fn split_albums_need_numbered_tracks_and_distinct_credits() {
    let on = |id, artist: &str, number| {
        let mut t = on_album(
            track(id, &format!("Song {id}"), artist, 180, id as u8),
            "Live",
        );
        t.track_number = number;
        t
    };
    // One artist spelled twice is a similar name, not a compilation.
    let spelled = [on(1, "Pink Floyd", Some(1)), on(2, "pink floyd", Some(2))];
    assert!(of_kind(&spelled, FindingKind::SplitAlbum).is_empty());
    // Two artists' unnumbered "Live" albums.
    let unnumbered = [on(1, "A", None), on(2, "B", None)];
    assert!(of_kind(&unnumbered, FindingKind::SplitAlbum).is_empty());
}

#[test]
fn numbers_joined_to_words_and_works_and_guests_stay_in_titles() {
    let album = |titles: &[&str], name: &str| -> Vec<Track> {
        (0..titles.len())
            .map(|i| on_album(track(i as u64, titles[i], "X", 180, i as u8), name))
            .collect()
    };
    let untouched = |tracks: Vec<Track>| {
        let report = scan(&tracks);
        let titles: Vec<_> = report.findings.iter().filter(|f| is_title(f)).collect();
        assert!(titles.is_empty(), "{:?}", titles[0].reason);
    };
    untouched(album(&["8-Bit World", "1-800-273-8255", "3-D"], "Misc"));
    untouched(album(
        &[
            "Symphony No. 5 in C minor, Op. 67: I. Allegro con brio",
            "Symphony No. 5 in C minor, Op. 67: II. Andante con moto",
        ],
        "Symphonies",
    ));
    // The album's name starts only one title.
    untouched(album(
        &["Star Wars: Main Title", "Cantina Band"],
        "Star Wars",
    ));
    // Or leaves a version label.
    untouched(album(&["Hello (Live)", "Hello"], "Hello"));
    untouched(album(
        &["Song A (feat. Guest)", "Song B (feat. Guest)"],
        "Duets",
    ));
}

#[test]
fn the_album_name_at_the_start_of_every_title_is_preserved() {
    let album = "String Quartet No.3 \"Mishima\"";
    let titles = [
        "String Quartet No.3 \"Mishima\" I. 1957 - Award Montage",
        "String Quartet No.3 \"Mishima\" V. Blood Oath",
        "string quartet no.3 \"mishima\": VI. Mishima/Closing",
    ];
    let tracks: Vec<_> = titles
        .iter()
        .enumerate()
        .map(|(i, title)| on_album(track(i as u64, title, "Philip Glass", 180, i as u8), album))
        .collect();
    assert!(!scan(&tracks).findings.iter().any(is_title));
}

use tape_core::{TrackArtist, TrackArtists};

fn with_artists(mut t: Track, artists: &[&str]) -> Track {
    t.artists = TrackArtists::new(artists.iter().map(|n| TrackArtist::new(*n)).collect()).unwrap();
    t
}

fn names(value: &V) -> Vec<String> {
    let V::Artists(artists) = value else {
        panic!("not artists")
    };
    artists.names().map(str::to_owned).collect()
}

#[test]
fn a_joined_artist_is_split_once_a_part_exists_on_its_own() {
    let mut joined = with_artists(
        track(1, "A", "x", 180, 1),
        &["Mc Solaar", "Disiz & Theodora", "Z"],
    );
    joined.artists = {
        let mut list: Vec<_> = joined.artists.iter().cloned().collect();
        list[0].sort_name = Some("Solaar, Mc".into());
        list[1].sort_name = Some("joined".into());
        TrackArtists::new(list).unwrap()
    };
    let other = with_artists(
        track(2, "B", "x", 180, 2),
        &["Disiz & Theodora", "Theodora"],
    );
    let alone = track(3, "C", "Disiz", 180, 3);
    let tracks = [joined, other, alone];
    let findings = of_kind(&tracks, FindingKind::SplitArtists);
    assert_eq!(findings.len(), 1);
    let fix = fix_of(&findings[0]);
    assert_eq!(findings[0].subject, "Disiz & Theodora");
    assert_eq!(findings[0].reason, "One artist name that holds 2 artists");
    assert_eq!(fix.action, "Split into 2 artists for 2 tracks");
    assert_eq!(
        names(&fix.changes[0].after),
        ["Mc Solaar", "Disiz", "Theodora", "Z"]
    );
    let V::Artists(first) = &fix.changes[0].after else {
        panic!()
    };
    assert_eq!(first.as_slice()[0].sort_name.as_deref(), Some("Solaar, Mc"));
    assert!(first.as_slice()[1].sort_name.is_none());
    // "Theodora" is already in the second track's list.
    assert_eq!(names(&fix.changes[1].after), ["Disiz", "Theodora"]);
}

#[test]
fn real_names_and_album_artists_are_not_split() {
    let tracks = [
        track(1, "A", "Simon & Garfunkel", 180, 1),
        track(2, "B", "Earth, Wind & Fire", 180, 2),
    ];
    assert!(of_kind(&tracks, FindingKind::SplitArtists).is_empty());
    // A part that is only an album artist counts as existing; album artists stay whole.
    let mut a = track(3, "C", "Disiz", 180, 3);
    a.album_artist = Some("Disiz & Theodora".into());
    let b = track(4, "D", "Theodora", 180, 4);
    assert!(of_kind(&[a.clone(), b], FindingKind::SplitArtists).is_empty());
    let mut c = track(5, "E", "Someone", 180, 5);
    c.album_artist = Some("Theodora".into());
    let d = track(6, "F", "Theodora & Disiz", 180, 6);
    let findings = of_kind(&[c, d], FindingKind::SplitArtists);
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].tracks.len(), 1);
}

#[test]
fn splitting_uses_every_separator_and_skips_tracks_where_the_result_would_overflow() {
    let joined = "Disiz x Theodora FEAT. Mia ft. Ned";
    let list = [joined, "A", "B", "C", "D", "E"];
    let tracks = [
        with_artists(track(1, "A", "x", 180, 1), &list),
        track(2, "B", "Mia", 180, 2),
        with_artists(track(3, "C", "x", 180, 3), &list[..5]),
    ];
    let findings = of_kind(&tracks, FindingKind::SplitArtists);
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].tracks, [tracks[2].id.clone()]);
    assert_eq!(findings[0].reason, "One artist name that holds 4 artists");
    assert_eq!(
        names(&fix_of(&findings[0]).changes[0].after),
        ["Disiz", "Theodora", "Mia", "Ned", "A", "B", "C", "D"]
    );
}

#[test]
fn guest_credits_move_from_titles_to_artists() {
    let titles = [
        "One (feat. Mia)",
        "Two [Ft Mia & Ned]",
        "Three (featuring Mia)",
        "Four feat. Mia",
        "Five (with Mia)",
        "Six (Live)",
        "Seven (feat. )",
        "Eight with Mia",
    ];
    let tracks: Vec<_> = titles
        .iter()
        .enumerate()
        .map(|(n, title)| on_album(track(n as u64, title, "Band", 180, n as u8), "Album"))
        .collect();
    let findings = of_kind(&tracks, FindingKind::TitleGuests);
    assert_eq!(findings.len(), 1);
    let finding = &findings[0];
    assert_eq!(finding.tracks.len(), 5);
    let fix = fix_of(finding);
    assert_eq!(fix.action, "Move guests to artists for 5 tracks");
    assert_eq!(
        finding.reason,
        "5 titles credit a guest: \"One (feat. Mia)\" …"
    );
    let after: Vec<_> = fix.changes.iter().map(|e| e.after.clone()).collect();
    assert_eq!(after[0], V::Title("One".into()));
    assert_eq!(names(&after[1]), ["Band", "Mia"]);
    assert_eq!(after[2], V::Title("Two".into()));
    assert_eq!(names(&after[3]), ["Band", "Mia", "Ned"]);
    assert_eq!(after[4], V::Title("Three".into()));
    assert_eq!(after[6], V::Title("Four".into()));
    assert_eq!(after[8], V::Title("Five".into()));
}

#[test]
fn several_guests_are_split_unless_the_whole_text_is_an_artist() {
    let tracks = [
        on_album(track(1, "One feat. Mia, Ned & Bo", "Band", 180, 1), "Album"),
        on_album(track(2, "Two (feat. Ana & Bo)", "Band", 180, 2), "Album"),
        track(3, "y", "Ana & Bo", 180, 3),
    ];
    let findings = of_kind(&tracks, FindingKind::TitleGuests);
    let changes = &fix_of(&findings[0]).changes;
    assert_eq!(names(&changes[1].after), ["Band", "Mia", "Ned", "Bo"]);
    assert_eq!(names(&changes[3].after), ["Band", "Ana & Bo"]);
}

#[test]
fn a_guest_that_does_not_fit_is_left_in_the_title() {
    let full = ["A", "B", "C", "D", "E", "F", "G", "H"];
    let tracks = [
        on_album(
            with_artists(track(1, "One (feat. Mia)", "x", 180, 1), &full),
            "Album",
        ),
        on_album(
            with_artists(track(2, "Two (feat. H)", "x", 180, 2), &full),
            "Album",
        ),
    ];
    let findings = of_kind(&tracks, FindingKind::TitleGuests);
    // The second guest is already listed: only its title is cleaned.
    assert_eq!(findings[0].tracks, [tracks[1].id.clone()]);
    let changes = &fix_of(&findings[0]).changes;
    assert_eq!(changes.len(), 2);
    assert_eq!(changes[0].after, V::Title("Two".into()));
    assert_eq!(changes[1].before, V::Artists(tracks[1].artists.clone()));
    assert_eq!(changes[1].after, changes[1].before);
    assert!(of_kind(&tracks[..1], FindingKind::TitleGuests).is_empty());
}

#[test]
fn title_cleanup_only_blocks_guests_on_the_same_track() {
    let tracks = [
        on_album(
            track(4, "Woman (feat. Lana Del Rey)", "Cat Power", 180, 4),
            "Wanderer",
        ),
        on_album(
            track(11, "Wanderer / Exit", "Cat Power", 180, 11),
            "Wanderer",
        ),
        on_album(
            track(12, "12 - Song (feat. Mia)", "Cat Power", 180, 12),
            "Wanderer",
        ),
    ];
    let noise = of_kind(&tracks, FindingKind::TitleNoise);
    assert_eq!(noise[0].tracks, [tracks[2].id.clone()]);
    let guests = of_kind(&tracks, FindingKind::TitleGuests);
    assert_eq!(guests[0].tracks, [tracks[0].id.clone()]);
    let changes = &fix_of(&guests[0]).changes;
    assert_eq!(changes[0].after, V::Title("Woman".into()));
    assert_eq!(names(&changes[1].after), ["Cat Power", "Lana Del Rey"]);
}

#[test]
fn guest_credits_wait_for_title_fields_and_title_noise() {
    let tracks: Vec<_> = [
        "Animal (feat. Mia) (Main Version)",
        "Pain (Main Version)",
        "Late (Main Version)",
    ]
    .iter()
    .enumerate()
    .map(|(n, title)| on_album(track(n as u64, title, "Band", 180, n as u8), "One-X"))
    .collect();
    assert_eq!(of_kind(&tracks, FindingKind::TitleNoise).len(), 1);
    assert!(of_kind(&tracks, FindingKind::TitleGuests).is_empty());
}
