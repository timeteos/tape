use super::*;

#[test]
fn the_rail_carries_its_step_and_a_label_for_each_tick() {
    let rail = ListingRail {
        step: 3,
        ticks: vec![
            Some(SortValue::Text("Abba".into())),
            None,
            Some(SortValue::Year(1999)),
            Some(SortValue::Seconds(59)),
            Some(SortValue::Seconds(61)),
            Some(SortValue::Seconds(3_600 + 125)),
        ],
    };
    let dto = RailDto::try_from(&rail).unwrap();
    assert_eq!(dto.step, 3);
    assert_eq!(
        serde_json::to_value(&dto).unwrap(),
        serde_json::json!({
            "step": 3,
            "ticks": ["Abba", null, "1999", "00:59", "01:01", "1:02:05"],
        })
    );
}

#[test]
fn a_listing_view_sends_its_rail() {
    let mut view = tape_app::ArtistsViewModel::default();
    view.window.metadata.rail = ListingRail {
        step: 2,
        ticks: vec![Some(SortValue::Text("A".into()))],
    };
    let dto = ArtistDataDto::try_from(view).unwrap();
    assert_eq!(
        serde_json::to_value(dto.rail).unwrap(),
        serde_json::json!({ "step": 2, "ticks": ["A"] })
    );
}

#[test]
fn rail_rows_carry_what_a_rail_drag_shows() {
    let mut view = tape_app::ArtistsViewModel::default();
    let mut artist = ArtistRowViewModel {
        id: tape_core::ArtistId("artist:a".into()),
        name: "Abba".into(),
        artwork: Some(tape_app::Artwork {
            thumbnails: vec![(64, "/cache/abba.jpg".into())],
            original: None,
            size: tape_app::ImageSize {
                width: 600,
                height: 400,
            },
        }),
        files: Default::default(),
    };
    artist.files.tracks = 2;
    view.window.rail_rows = vec![tape_app::RailRow {
        index: 7,
        row: artist,
    }]
    .into();
    let rows = RailRowDto::of(&CatalogViewModel::Artists(view)).unwrap();
    assert_eq!(
        serde_json::to_value(rows).unwrap(),
        serde_json::json!([{
            "index": 7,
            "blob": null,
            "title": "Abba",
            "subtitle": "2 songs",
            "detail": null,
            "artwork": {
                "thumbnails": [[64, "/cache/abba.jpg"]],
                "original": null,
                "size": { "width": 600, "height": 400 },
            },
            "file": null,
        }])
    );
    assert!(
        RailRowDto::of(&CatalogViewModel::default())
            .unwrap()
            .is_empty()
    );
}

#[test]
fn artist_detail_splits_own_and_featured_albums() {
    let artist_id = tape_core::ArtistId("artist:Disiz".into());
    let other_id = tape_core::ArtistId("artist:Theodora".into());
    let album =
        |id: &str, name: &str, credit_id: Option<tape_core::ArtistId>, credit_name: &str| {
            AlbumViewModel {
                id: tape_core::AlbumId(id.into()),
                name: name.into(),
                artist_name: credit_name.into(),
                artist_id: credit_id,
                year: Some(2025),
                artwork: None,
                cover: None,
                files: Default::default(),
                tracks: Vec::new(),
                discs: Vec::new(),
            }
        };
    let view = ArtistViewModel {
        id: artist_id.clone(),
        name: "Disiz".into(),
        image: None,
        avatar_artwork: None,
        banner: None,
        banner_artwork: None,
        files: Default::default(),
        albums: vec![
            album("a1", "Own Album", Some(artist_id.clone()), "Disiz"),
            album("a2", "Guest Album", Some(other_id), "Theodora"),
            album("a3", "Unknown Credit", None, "Unknown artist"),
        ],
    };
    let dto = ArtistDetailDto::try_from(view).unwrap();
    assert_eq!(dto.artist.album_count, 3);
    assert_eq!(dto.sections.albums[0].album.year, Some(2025));
    assert_eq!(
        dto.sections
            .albums
            .iter()
            .map(|a| a.album.album_id.as_str())
            .collect::<Vec<_>>(),
        vec!["a1"]
    );
    assert_eq!(
        dto.sections
            .featured_albums
            .iter()
            .map(|a| a.album.album_id.as_str())
            .collect::<Vec<_>>(),
        vec!["a2", "a3"]
    );

    let mut albums_view = tape_app::AlbumsViewModel::default();
    albums_view.window.rail_rows = vec![tape_app::RailRow {
        index: 0,
        row: AlbumRowViewModel {
            id: tape_core::AlbumId("a1".into()),
            title: "Own Album".into(),
            artist: "Disiz".into(),
            year: Some(2025),
            artwork: None,
            files: Default::default(),
        },
    }]
    .into();
    let rail_rows = RailRowDto::of(&CatalogViewModel::Albums(albums_view)).unwrap();
    assert_eq!(rail_rows[0].detail.as_deref(), Some("2025"));
}
