use tape_catalog::{
    AddTag, AddTrack, ApplyOutcome, BlobCacheEntry, BlobCacheStatus, Catalog, CatalogConfig,
};
use tape_core::{
    AlbumGroupQuery, AlbumId, AlbumSort, ArtistId, BlobId, DeviceId, NodeId, OpId, Operation,
    OperationKind, Tag, TagId, TagQuery, TrackFilter, TrackId, TrackQuery, TrackSort,
    TrackSortOrder, TrackSource, VersionVector,
};
use tempfile::tempdir;

async fn test_catalog() -> Catalog {
    let dir = tempdir().unwrap();
    let path = dir.path().join("catalog.db");
    let catalog = Catalog::create(CatalogConfig {
        db_path: path,
        device_id: DeviceId::from("desktop"),
        node_id: NodeId::from("node-a"),
        device_name: "Test Desktop".to_owned(),
        library_name: "Test Library".to_owned(),
    })
    .await
    .unwrap();
    std::mem::forget(dir);
    catalog
}

fn track(
    id: &str,
    title: &str,
    album_id: Option<&str>,
    album_title: Option<&str>,
    track_number: u32,
) -> AddTrack {
    AddTrack {
        track_id: TrackId::from(id),
        blob_id: BlobId::from(format!("blob-{id}")),
        blob_size_bytes: 1024,
        title: title.to_owned(),
        album_id: album_id.map(AlbumId::from),
        album_title: album_title.map(str::to_owned),
        artist_id: ArtistId::from("artist-1"),
        artist_name: "Daft Punk".to_owned(),
        track_number: Some(track_number),
        disc_number: Some(1),
        release_year: Some(2001),
        duration_seconds: Some(240),
        source: TrackSource::Missing,
    }
}

#[tokio::test]
async fn add_track_inserts_operation_and_projection_row() {
    let catalog = test_catalog().await;
    let id = catalog
        .add_track(track(
            "track-1",
            "Digital Love",
            Some("album-1"),
            Some("Discovery"),
            3,
        ))
        .await
        .unwrap();

    assert_eq!(id, TrackId::from("track-1"));
    let track = catalog.track(&id).await.unwrap().unwrap();
    assert_eq!(track.title, "Digital Love");
    assert_eq!(track.album_title.as_deref(), Some("Discovery"));

    let operations = catalog.local_operations().await.unwrap();
    assert_eq!(operations.len(), 1);
    assert_eq!(operations[0].id.sequence, 1);
}

#[tokio::test]
async fn open_missing_catalog_does_not_create_database() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("missing.db");

    let error = match Catalog::open(CatalogConfig {
        db_path: path.clone(),
        device_id: DeviceId::from("desktop"),
        node_id: NodeId::from("node-a"),
        device_name: "Test Desktop".to_owned(),
        library_name: "Test Library".to_owned(),
    })
    .await
    {
        Ok(_) => panic!("missing catalog opened successfully"),
        Err(error) => error,
    };

    assert!(matches!(error, tape_catalog::CatalogError::NotFound(_)));
    assert!(!path.exists());
}

#[tokio::test]
async fn open_existing_catalog_does_not_rewrite_local_identity() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("catalog.db");
    let catalog = Catalog::create(CatalogConfig {
        db_path: path.clone(),
        device_id: DeviceId::from("desktop"),
        node_id: NodeId::from("node-a"),
        device_name: "Test Desktop".to_owned(),
        library_name: "Test Library".to_owned(),
    })
    .await
    .unwrap();
    let original_device = catalog.local_device_info().await.unwrap();
    drop(catalog);

    let opened = Catalog::open(CatalogConfig {
        db_path: path,
        device_id: DeviceId::from("phone"),
        node_id: NodeId::from("node-b"),
        device_name: "Test Phone".to_owned(),
        library_name: "Test Library".to_owned(),
    })
    .await
    .unwrap();

    assert_eq!(opened.device_id(), &DeviceId::from("phone"));
    assert_eq!(opened.node_id(), &NodeId::from("node-b"));
    assert_eq!(opened.local_device_info().await.unwrap(), original_device);
}

#[tokio::test]
async fn local_operations_emit_operation_events_after_commit() {
    let catalog = test_catalog().await;
    let mut events = catalog.subscribe_operations();

    catalog
        .add_tag(AddTag {
            tag_id: TagId::from("tag-local"),
            name: "local".to_owned(),
        })
        .await
        .unwrap();

    let event = tokio::time::timeout(std::time::Duration::from_secs(1), events.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(event.operation.id.device_id, DeviceId::from("desktop"));
    assert_eq!(event.operation.id.sequence, 1);
}

#[tokio::test]
async fn remote_operations_do_not_emit_local_operation_events() {
    let catalog = test_catalog().await;
    let mut events = catalog.subscribe_operations();
    let operation = Operation {
        id: OpId::new("phone", 1),
        basis: VersionVector::default(),
        kind: OperationKind::RegisterTag {
            tag: Tag {
                id: TagId::from("tag-remote"),
                name: "remote".to_owned(),
            },
        },
    };

    assert_eq!(
        catalog.apply_remote_operation(operation).await.unwrap(),
        ApplyOutcome::Applied
    );
    assert!(
        tokio::time::timeout(std::time::Duration::from_millis(50), events.recv())
            .await
            .is_err()
    );
}

#[tokio::test]
async fn track_queries_filter_sort_and_page_in_sql() {
    let catalog = test_catalog().await;
    catalog
        .add_track(track(
            "track-1",
            "Around the World",
            Some("album-1"),
            Some("Homework"),
            1,
        ))
        .await
        .unwrap();
    catalog
        .add_track(track(
            "track-2",
            "Digital Love",
            Some("album-2"),
            Some("Discovery"),
            3,
        ))
        .await
        .unwrap();
    catalog
        .add_track(track(
            "track-3",
            "Aerodynamic",
            Some("album-2"),
            Some("Discovery"),
            2,
        ))
        .await
        .unwrap();
    let tag_id = catalog
        .add_tag(AddTag {
            tag_id: TagId::from("tag-dance"),
            name: "dance".to_owned(),
        })
        .await
        .unwrap();
    catalog
        .add_tag_to_track(&TrackId::from("track-2"), &tag_id)
        .await
        .unwrap();

    let tagged = catalog
        .tracks(TrackQuery::new().filter(TrackFilter::has_tag(tag_id.clone())))
        .await
        .unwrap();
    assert_eq!(tagged.len(), 1);
    assert_eq!(tagged[0].tags, vec![tag_id]);
    let untagged = catalog
        .tracks(TrackQuery::new().filter(TrackFilter::has_no_tags()))
        .await
        .unwrap();
    assert_eq!(
        untagged
            .iter()
            .map(|track| track.id.0.as_str())
            .collect::<Vec<_>>(),
        vec!["track-3", "track-1"]
    );
    assert_eq!(
        catalog
            .count_tracks(TrackFilter::text("digital"))
            .await
            .unwrap(),
        1
    );
    assert_eq!(catalog.count_tracks(TrackFilter::All).await.unwrap(), 3);

    let discovery = catalog
        .tracks(
            TrackQuery::new()
                .filter(TrackFilter::album("album-2"))
                .sort([TrackSort::TrackNumber]),
        )
        .await
        .unwrap();
    assert_eq!(
        discovery
            .iter()
            .map(|track| track.id.0.as_str())
            .collect::<Vec<_>>(),
        vec!["track-3", "track-2"]
    );

    let page = catalog
        .tracks(
            TrackQuery::new()
                .sort([TrackSort::Title])
                .limit(1)
                .offset(1),
        )
        .await
        .unwrap();
    assert_eq!(page.len(), 1);
    assert_eq!(page[0].title, "Around the World");
}

#[tokio::test]
async fn tags_can_be_added_to_tracks_and_deleted() {
    let catalog = test_catalog().await;
    catalog
        .add_track(track("track-1", "One More Time", None, None, 1))
        .await
        .unwrap();
    catalog
        .add_track(track("track-2", "Digital Love", None, None, 2))
        .await
        .unwrap();
    let tag_id = catalog
        .add_tag(AddTag {
            tag_id: TagId::from("tag-dance"),
            name: "dance".to_owned(),
        })
        .await
        .unwrap();

    let summary = catalog
        .add_tag_to_tracks(
            vec![TrackId::from("track-1"), TrackId::from("track-2")],
            tag_id.clone(),
        )
        .await
        .unwrap();
    assert_eq!(summary.applied, 2);

    let tagged = catalog
        .tracks(TrackQuery::new().filter(TrackFilter::has_tag(tag_id.clone())))
        .await
        .unwrap();
    assert_eq!(tagged.len(), 2);
    let rows = catalog.track_view_rows(TrackQuery::new()).await.unwrap();
    assert!(rows.iter().all(|row| row.tag_ids == vec![tag_id.clone()]));

    catalog.delete_tag(tag_id.clone()).await.unwrap();

    assert!(catalog.tag(&tag_id).await.unwrap().is_none());
    assert!(
        catalog
            .tracks(TrackQuery::new().filter(TrackFilter::has_tag(tag_id)))
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        catalog
            .track(&TrackId::from("track-1"))
            .await
            .unwrap()
            .unwrap()
            .tags
            .is_empty()
    );
}

#[tokio::test]
async fn track_view_rows_sort_by_artist_album_date_album_and_track_number_in_sql() {
    let catalog = test_catalog().await;
    let tracks = [
        sorted_track("track-1", "Alpha", "First", 2020, 1),
        sorted_track("track-2", "Zed", "Older", 2010, 1),
        sorted_track("track-3", "Zed", "Newer B", 2020, 1),
        sorted_track("track-4", "Zed", "Newer B", 2020, 2),
        sorted_track("track-5", "Zed", "Newer A", 2020, 1),
    ];

    for track in tracks {
        catalog.add_track(track).await.unwrap();
    }

    let rows = catalog
        .track_view_rows(TrackQuery::new().sort_orders([
            TrackSortOrder::new(TrackSort::Artist, true),
            TrackSortOrder::new(TrackSort::AlbumReleaseDate, true),
            TrackSortOrder::new(TrackSort::Album, true),
            TrackSortOrder::new(TrackSort::TrackNumber, true),
        ]))
        .await
        .unwrap();

    assert_eq!(
        rows.iter()
            .map(|track| track.track_id.0.as_str())
            .collect::<Vec<_>>(),
        vec!["track-1", "track-2", "track-5", "track-3", "track-4"]
    );
}

#[tokio::test]
async fn tag_usage_orders_by_last_used_and_counts_tracks() {
    let catalog = test_catalog().await;
    catalog
        .add_track(track("track-1", "One More Time", None, None, 1))
        .await
        .unwrap();
    catalog
        .add_track(track("track-2", "Digital Love", None, None, 2))
        .await
        .unwrap();
    catalog
        .add_tag(AddTag {
            tag_id: TagId::from("tag-first"),
            name: "first".to_owned(),
        })
        .await
        .unwrap();
    catalog
        .add_tag(AddTag {
            tag_id: TagId::from("tag-second"),
            name: "second".to_owned(),
        })
        .await
        .unwrap();

    let usage = catalog.tag_usage(TagQuery::new()).await.unwrap();
    assert_eq!(
        usage
            .iter()
            .map(|tag| (tag.tag.id.0.as_str(), tag.last_used, tag.track_count))
            .collect::<Vec<_>>(),
        vec![("tag-second", 2, 0), ("tag-first", 1, 0)]
    );

    catalog
        .add_tag_to_track("track-1", "tag-first")
        .await
        .unwrap();
    catalog
        .add_tag_to_track("track-1", "tag-second")
        .await
        .unwrap();
    catalog
        .add_tag_to_track("track-2", "tag-second")
        .await
        .unwrap();

    let usage = catalog.tag_usage(TagQuery::new()).await.unwrap();
    assert_eq!(
        usage
            .iter()
            .map(|tag| tag.tag.id.0.as_str())
            .collect::<Vec<_>>(),
        vec!["tag-second", "tag-first"]
    );
    assert_eq!(usage[0].last_used, 4);
    assert_eq!(usage[0].track_count, 2);
    assert_eq!(usage[1].last_used, 2);
    assert_eq!(usage[1].track_count, 1);
}

fn sorted_track(
    id: &str,
    artist_name: &str,
    album_title: &str,
    release_year: i32,
    track_number: u32,
) -> AddTrack {
    let mut track = track(
        id,
        id,
        Some(&format!("album-{artist_name}-{album_title}-{release_year}")),
        Some(album_title),
        track_number,
    );
    track.artist_id = ArtistId::from(format!("artist-{artist_name}"));
    track.artist_name = artist_name.to_owned();
    track.release_year = Some(release_year);
    track
}

#[tokio::test]
async fn album_groups_count_tracks_and_honor_track_filters() {
    let catalog = test_catalog().await;
    catalog
        .add_track(track(
            "track-1",
            "One More Time",
            Some("album-1"),
            Some("Discovery"),
            1,
        ))
        .await
        .unwrap();
    catalog
        .add_track(track(
            "track-2",
            "Aerodynamic",
            Some("album-1"),
            Some("Discovery"),
            2,
        ))
        .await
        .unwrap();
    catalog
        .add_track(track(
            "track-3",
            "Rollin'",
            Some("album-2"),
            Some("Homework"),
            7,
        ))
        .await
        .unwrap();
    catalog
        .add_tag(AddTag {
            tag_id: TagId::from("tag-favorite"),
            name: "favorite".to_owned(),
        })
        .await
        .unwrap();
    catalog
        .add_tag_to_track(&TrackId::from("track-1"), &TagId::from("tag-favorite"))
        .await
        .unwrap();

    let groups = catalog
        .album_groups(
            AlbumGroupQuery::new()
                .tracks_matching(TrackFilter::has_tag("tag-favorite"))
                .sort([AlbumSort::Title]),
        )
        .await
        .unwrap();

    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].title, "Discovery");
    assert_eq!(groups[0].track_count, 1);
    assert_eq!(groups[0].total_duration_seconds, Some(240));
}

#[tokio::test]
async fn duplicate_remote_operation_is_ignored() {
    let catalog = test_catalog().await;
    let operation = Operation {
        id: OpId::new("phone", 1),
        basis: VersionVector::default(),
        kind: OperationKind::RegisterTag {
            tag: Tag {
                id: TagId::from("tag-remote"),
                name: "remote".to_owned(),
            },
        },
    };

    assert_eq!(
        catalog
            .apply_remote_operation(operation.clone())
            .await
            .unwrap(),
        ApplyOutcome::Applied
    );
    assert_eq!(
        catalog.apply_remote_operation(operation).await.unwrap(),
        ApplyOutcome::Duplicate
    );
    assert_eq!(catalog.tags(TagQuery::new()).await.unwrap().len(), 1);
}

#[tokio::test]
async fn missing_artwork_blob_ids_returns_referenced_artwork_not_present_in_cache() {
    let catalog = test_catalog().await;
    catalog
        .add_track(track(
            "track-1",
            "Digital Love",
            Some("album-1"),
            Some("Discovery"),
            3,
        ))
        .await
        .unwrap();
    catalog
        .add_track(track(
            "track-2",
            "One More Time",
            Some("album-1"),
            Some("Discovery"),
            1,
        ))
        .await
        .unwrap();

    let cover_a = BlobId::from("blob-cover-a");
    let cover_b = BlobId::from("blob-cover-b");
    catalog
        .set_cover_art("track-1", cover_a.clone(), 12)
        .await
        .unwrap();
    catalog
        .set_cover_art("track-2", cover_b.clone(), 12)
        .await
        .unwrap();
    catalog
        .upsert_blob_entry(BlobCacheEntry {
            blob_id: cover_a.clone(),
            status: BlobCacheStatus::Present,
            local_path: Some(std::path::PathBuf::from("/tmp/cover-a.jpg")),
            size_bytes: Some(12),
        })
        .await
        .unwrap();

    assert_eq!(
        catalog.missing_artwork_blob_ids().await.unwrap(),
        vec![cover_b.clone()]
    );
    assert_eq!(
        catalog.missing_artwork_blobs().await.unwrap()[0].size_bytes,
        12
    );
    assert_eq!(
        catalog
            .blob_metadata(&cover_b)
            .await
            .unwrap()
            .unwrap()
            .size_bytes,
        12
    );
}

#[tokio::test]
async fn legacy_json_state_database_is_rejected_by_schema_validation() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("catalog.db");
    let database = libsql::Builder::new_local(path.clone())
        .build()
        .await
        .unwrap();
    let connection = database.connect().unwrap();
    connection
        .execute_batch(
            r#"
            CREATE TABLE catalog_state (
                singleton INTEGER PRIMARY KEY CHECK (singleton = 1),
                payload TEXT NOT NULL
            );
            "#,
        )
        .await
        .unwrap();

    let error = match Catalog::open(CatalogConfig {
        db_path: path,
        device_id: DeviceId::from("desktop"),
        node_id: NodeId::from("node-a"),
        device_name: "Test Desktop".to_owned(),
        library_name: "Test Library".to_owned(),
    })
    .await
    {
        Ok(_) => panic!("legacy catalog opened successfully"),
        Err(error) => error,
    };

    assert!(matches!(error, tape_catalog::CatalogError::Schema(_)));
    assert!(error.to_string().contains("previous catalog format"));
}
