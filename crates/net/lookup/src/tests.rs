use super::*;

async fn cache_response(lookup: &Lookup, url: &str, bytes: &[u8]) -> PathBuf {
    let path = lookup.cache_path(&Url::parse(url).unwrap(), MAX_BODY, false);
    tokio::fs::write(&path, bytes).await.unwrap();
    path
}

#[tokio::test]
async fn search_publishes_small_previews_and_fetches_only_the_selected_source() {
    let dir = tempfile::tempdir().unwrap();
    let lookup = Lookup::new(dir.path().into()).unwrap();
    let id = "12345678-1234-1234-1234-123456789abc";
    let mut url = Url::parse("https://musicbrainz.org/ws/2/release/").unwrap();
    url.query_pairs_mut()
        .append_pair("query", "artist:\"Artist\" AND release:\"Album\"")
        .append_pair("fmt", "json")
        .append_pair("limit", "4");
    cache_response(
        &lookup,
        url.as_str(),
        serde_json::json!({"releases": [
            {"id":id, "title":"Album", "score":100}
        ]})
        .to_string()
        .as_bytes(),
    )
    .await;
    cache_response(
        &lookup,
        &format!("https://coverartarchive.org/release/{id}/"),
        br#"{"images":[{"id":42,"front":true,"approved":true}]}"#,
    )
    .await;
    let mut image = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(250, 150)
        .write_to(&mut image, image::ImageFormat::Png)
        .unwrap();
    cache_response(
        &lookup,
        &format!("https://coverartarchive.org/release/{id}/42-250.jpg"),
        &image.into_inner(),
    )
    .await;
    let full_url = format!("https://coverartarchive.org/release/{id}/42-1200.jpg");
    // Its size comes from the first bytes only, cached apart from the whole image.
    let mut full = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(1200, 900)
        .write_to(&mut full, image::ImageFormat::Png)
        .unwrap();
    let image_url = Url::parse(&full_url).unwrap();
    tokio::fs::write(
        lookup.cache_path(&image_url, 64 * 1024, true),
        &full.into_inner()[..64],
    )
    .await
    .unwrap();
    let full_path = lookup.cache_path(&image_url, MAX_BODY, false);
    let candidates = std::sync::Mutex::new(Vec::new());
    let collect = |c: CoverCandidate| {
        assert!(
            !full_path.exists(),
            "search must not download the full image"
        );
        assert!(c.thumbnail_path.exists());
        candidates.lock().unwrap().push(c);
    };
    lookup
        .musicbrainz_covers("Artist", "Album", &collect)
        .await
        .unwrap();
    let candidates = candidates.into_inner().unwrap();
    assert_eq!(candidates.len(), 1);
    assert_eq!(candidates[0].source, CoverSource::MusicBrainz);
    assert_eq!(candidates[0].id, id);
    assert_eq!(candidates[0].image_url.as_str(), full_url);
    assert_eq!(candidates[0].size, Some((1200, 900)));
    assert!(!full_path.exists());
    cache_response(&lookup, &full_url, b"selected full source").await;
    let downloaded = lookup.download_cover(&candidates[0]).await.unwrap();
    assert_eq!(downloaded, full_path);
    assert_eq!(
        tokio::fs::read(downloaded).await.unwrap(),
        b"selected full source"
    );
    let mut invalid = candidates[0].clone();
    invalid.image_url = Url::parse("https://evil.test/cover.jpg").unwrap();
    assert!(lookup.download_cover(&invalid).await.is_err());

    // A later edition failing is skipped and counted: the search goes on.
    let other = "87654321-1234-1234-1234-123456789abc";
    cache_response(
        &lookup,
        url.as_str(),
        serde_json::json!({"releases": [
            {"id":id, "title":"Album", "score":100},
            {"id":other, "title":"Other edition", "score":90}
        ]})
        .to_string()
        .as_bytes(),
    )
    .await;
    cache_response(
        &lookup,
        &format!("https://coverartarchive.org/release/{other}/"),
        b"invalid json",
    )
    .await;
    let published = std::sync::Mutex::new(Vec::new());
    let failed = lookup
        .musicbrainz_covers("Artist", "Album", &|c| published.lock().unwrap().push(c))
        .await
        .unwrap();
    let published = published.into_inner().unwrap();
    assert_eq!(failed, 1);
    assert_eq!(published.len(), 1);
    assert_eq!(published[0].id, id);
}
#[test]
fn queries_are_escaped_and_redirects_cannot_leave_trusted_https_hosts() {
    assert_eq!(escape("A\" OR artist:*"), "A\\\" OR artist\\:\\*");
    for url in [
        "http://archive.org/a",
        "https://archive.org.evil.test/a",
        "https://localhost/a",
        "https://user:pass@archive.org/a",
    ] {
        assert!(!allowed(&Url::parse(url).unwrap()));
    }
    for url in [
        "https://coverartarchive.org/a",
        "https://ia800001.us.archive.org/a",
        "https://api.deezer.com/search/album",
        "https://cdn-images.dzcdn.net/images/cover/x/1000x1000.jpg",
        "https://itunes.apple.com/search",
        "https://is1-ssl.mzstatic.com/image/x/100x100bb.jpg",
    ] {
        assert!(allowed(&Url::parse(url).unwrap()));
    }
    for url in [
        "https://evildzcdn.net/a",
        "https://mzstatic.com.evil.test/a",
        "http://itunes.apple.com/search",
    ] {
        assert!(!allowed(&Url::parse(url).unwrap()));
    }
}

#[test]
fn each_service_has_its_own_gate() {
    let gate = |url: &str, expected: &Gate| {
        assert!(
            std::ptr::eq(gate_for(&Url::parse(url).unwrap()), expected),
            "{url}"
        );
    };
    gate("https://musicbrainz.org/ws/2/", &MUSICBRAINZ);
    gate("https://coverartarchive.org/a", &MUSICBRAINZ);
    gate("https://api.deezer.com/search", &DEEZER);
    gate("https://itunes.apple.com/search", &ITUNES);
    gate("https://e-cdns-images.dzcdn.net/a", &DEEZER_IMAGES);
    gate("https://is3-ssl.mzstatic.com/a", &APPLE_IMAGES);
}

#[test]
fn deezer_hits_keep_the_searched_artist_and_the_big_cover() {
    let data = serde_json::json!({"data": [
        {"id": 302127, "title": "Discovery", "nb_tracks": 14, "record_type": "album",
         "artist": {"name": "Daft Punk"},
         "cover_medium": "https://cdn-images.dzcdn.net/images/cover/abc/250x250-000000-80-0-0.jpg",
         "cover_xl": "https://cdn-images.dzcdn.net/images/cover/abc/1000x1000-000000-80-0-0.jpg"},
        {"id": 1, "title": "Daft Punk tribute", "nb_tracks": 9,
         "artist": {"name": "Somebody Else"},
         "cover_medium": "https://cdn-images.dzcdn.net/m.jpg",
         "cover_xl": "https://cdn-images.dzcdn.net/x.jpg"},
        {"id": 2, "title": "No cover", "artist": {"name": "daftpunk"}}
    ]});
    let found = deezer_covers(&data, "Daft  Punk").unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].source, CoverSource::Deezer);
    assert_eq!(found[0].id, "302127");
    assert_eq!(found[0].title, "Discovery");
    assert_eq!(found[0].track_count, Some(14));
    assert!(found[0].image_url.as_str().contains("/1000x1000-"));
    assert!(found[0].thumbnail_url.as_str().contains("/250x250-"));
    let error = serde_json::json!({"error": {"type": "Exception", "message": "Quota", "code": 4}});
    assert!(deezer_covers(&error, "Daft Punk").is_err());
}

#[test]
fn itunes_hits_keep_the_searched_artist_and_rewrite_the_artwork_size() {
    let data = serde_json::json!({"resultCount": 2, "results": [
        {"collectionId": 697194953, "collectionName": "Discovery", "artistName": "Daft Punk",
         "artworkUrl100": "https://is1-ssl.mzstatic.com/image/thumb/Music/x/cover.jpg/100x100bb.jpg",
         "releaseDate": "2001-03-12T08:00:00Z", "country": "USA", "trackCount": 14},
        {"collectionId": 5, "collectionName": "Other", "artistName": "Another",
         "artworkUrl100": "https://is1-ssl.mzstatic.com/image/thumb/Music/y/cover.jpg/100x100bb.jpg"}
    ]});
    let found = itunes_covers(&data, "daft punk").unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].source, CoverSource::ITunes);
    assert_eq!(found[0].id, "697194953");
    assert_eq!(found[0].date.as_deref(), Some("2001-03-12"));
    assert_eq!(found[0].country.as_deref(), Some("USA"));
    assert_eq!(found[0].track_count, Some(14));
    assert_eq!(
        found[0].thumbnail_url.as_str(),
        "https://is1-ssl.mzstatic.com/image/thumb/Music/x/cover.jpg/250x250bb.jpg"
    );
    assert_eq!(
        found[0].image_url.as_str(),
        "https://is1-ssl.mzstatic.com/image/thumb/Music/x/cover.jpg/1200x1200bb.jpg"
    );
}
#[test]
fn retry_after_seconds_and_http_date_are_honored() {
    assert_eq!(retry_delay(Some("60")), Duration::from_secs(60));
    assert_eq!(retry_delay(None), Duration::from_secs(5));
    let future = SystemTime::now() + Duration::from_secs(120);
    assert!(retry_delay(Some(&httpdate::fmt_http_date(future))) >= Duration::from_secs(118));
}
#[tokio::test]
async fn fresh_disk_cache_and_negative_cache_work_without_network() {
    let dir = tempfile::tempdir().unwrap();
    let lookup = Lookup::new(dir.path().into()).unwrap();
    let url = Url::parse("https://musicbrainz.org/ws/2/release/?test=offline").unwrap();
    let path = lookup.cache_path(&url, 100, false);
    tokio::fs::write(&path, b"cached").await.unwrap();
    assert_eq!(
        lookup.cached(url.clone(), 100, false).await.unwrap(),
        Some(b"cached".to_vec())
    );
    tokio::fs::write(&path, b"").await.unwrap();
    assert_eq!(lookup.cached(url, 100, false).await.unwrap(), None);
}

#[tokio::test(start_paused = true)]
async fn pacer_separates_requests_and_waits_out_a_short_server_cooldown() {
    let start = Instant::now();
    let mut next = start;
    let interval = Duration::from_millis(1100);
    pace(&mut next, interval).await.unwrap();
    pace(&mut next, interval).await.unwrap();
    assert!(start.elapsed() >= Duration::from_millis(1100));
    next = Instant::now() + Duration::from_secs(20);
    let cooldown = Instant::now();
    pace(&mut next, interval).await.unwrap();
    assert!(cooldown.elapsed() >= Duration::from_secs(20));
}

/// After a 429 with a one-hour Retry-After, a later search must fail at once
/// instead of showing "Searching…" for an hour, and keep the cooldown.
#[tokio::test]
async fn a_search_during_a_long_server_cooldown_fails_at_once_and_keeps_it() {
    let dir = tempfile::tempdir().unwrap();
    let lookup = Lookup::new(dir.path().into()).unwrap();
    let until = Instant::now() + Duration::from_secs(3600);
    *MUSICBRAINZ.lock().await = until;
    // Uncached: without the cooldown check this would wait, then go online.
    let result = tokio::time::timeout(
        Duration::from_secs(5),
        lookup.musicbrainz_covers("Cooldown artist", "Cooldown album", &|_| {
            panic!("no candidate can be found during a cooldown")
        }),
    )
    .await
    .expect("the search must not wait for the cooldown");
    assert_eq!(result.unwrap_err(), BUSY);
    let mut next = MUSICBRAINZ.lock().await;
    assert_eq!(*next, until, "the server's cooldown must stay in place");
    *next = Instant::now();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_writes_of_one_cache_entry_leave_one_whole_body() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("entry");
    let bodies: Vec<Vec<u8>> = (0..8u8).map(|n| vec![n; 4 * 1024 * 1024]).collect();
    let writes: Vec<_> = bodies
        .iter()
        .cloned()
        .map(|body| {
            let path = path.clone();
            tokio::spawn(async move { atomic_write(&path, &body).await })
        })
        .collect();
    for write in writes {
        write.await.unwrap().unwrap();
    }
    let written = std::fs::read(&path).unwrap();
    assert!(
        bodies.contains(&written),
        "the cache entry must be one writer's whole body"
    );
    let names: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(names, ["entry"], "no temporary file is left behind");
}

#[test]
fn online_previews_decode_with_limits_and_are_resized_before_display() {
    use image::{DynamicImage, ImageFormat};
    let mut bytes = std::io::Cursor::new(Vec::new());
    DynamicImage::new_rgb8(500, 300)
        .write_to(&mut bytes, ImageFormat::Png)
        .unwrap();
    let preview = thumbnail(bytes.into_inner()).unwrap();
    let preview = image::load_from_memory(&preview).unwrap();
    assert_eq!((preview.width(), preview.height()), (250, 150));
    assert!(thumbnail(vec![0xff, 0xd8, 0xff, 0]).is_err());
    let mut bytes = std::io::Cursor::new(Vec::new());
    DynamicImage::new_rgb8(10001, 1)
        .write_to(&mut bytes, ImageFormat::Png)
        .unwrap();
    assert!(thumbnail(bytes.into_inner()).is_err());
}

#[test]
fn album_years_uses_the_first_release_date_and_preserves_candidate_context() {
    let data = serde_json::json!({
        "release-groups": [
            {
                "title": "The Album",
                "artist-credit": [
                    {"name": "One", "joinphrase": " & "},
                    {"artist": {"name": "Two"}}
                ],
                "first-release-date": "1999-04-12",
                "disambiguation": "original"
            },
            {"title": "No date", "date": "2004"},
            {"title": "Unknown year", "first-release-date": "0000"},
            {"title": "Another match", "first-release-date": "2001"},
            {"title": "Outside limit", "first-release-date": "2020"}
        ]
    });
    let candidates = super::album_years(&data).unwrap();
    assert_eq!(candidates.len(), 2);
    assert_eq!(candidates[0].title, "The Album");
    assert_eq!(candidates[0].year, 1999);
    assert_eq!(candidates[0].artist, "One & Two");
    assert_eq!(candidates[0].disambiguation, "original");
    assert_eq!(candidates[1].year, 2001);
}

#[tokio::test]
async fn album_tracklists_fetch_recordings_order_by_expected_count_and_parse_multi_disc() {
    let dir = tempfile::tempdir().unwrap();
    let lookup = Lookup::new(dir.path().into()).unwrap();
    let deluxe_id = "11111111-1111-1111-1111-111111111111";
    let standard_id = "22222222-2222-2222-2222-222222222222";
    let mut search_url = Url::parse("https://musicbrainz.org/ws/2/release/").unwrap();
    search_url
        .query_pairs_mut()
        .append_pair(
            "query",
            "artist:\"Massive Attack\" AND release:\"Mezzanine\"",
        )
        .append_pair("fmt", "json")
        .append_pair("limit", "4");
    cache_response(
        &lookup,
        search_url.as_str(),
        serde_json::json!({"releases": [
            {
                "id": deluxe_id,
                "title": "Mezzanine",
                "status": "Official",
                "disambiguation": "2-CD Deluxe",
                "date": "2019",
                "country": "XW",
                "track-count": 3,
                "score": 100,
                "artist-credit": [{"name": "Massive Attack"}]
            },
            {
                "id": standard_id,
                "title": "Mezzanine",
                "status": "Official",
                "date": "1998-04-20",
                "country": "GB",
                "track-count": 2,
                "score": 95,
                "artist-credit": [{"name": "Massive Attack"}]
            }
        ]})
        .to_string()
        .as_bytes(),
    )
    .await;
    cache_response(
        &lookup,
        &format!("https://musicbrainz.org/ws/2/release/{standard_id}?inc=recordings&fmt=json"),
        serde_json::json!({
            "id": standard_id,
            "title": "Mezzanine",
            "media": [{
                "position": 1,
                "format": "12\" Vinyl",
                "tracks": [
                    {"number": "A1", "position": 1, "title": "Angel", "length": 379400},
                    {"number": "A2", "position": 2, "recording": {"title": "Risingson", "length": 298000}}
                ]
            }]
        })
        .to_string()
        .as_bytes(),
    )
    .await;
    cache_response(
        &lookup,
        &format!("https://musicbrainz.org/ws/2/release/{deluxe_id}?inc=recordings&fmt=json"),
        serde_json::json!({
            "id": deluxe_id,
            "title": "Mezzanine",
            "media": [
                {
                    "position": 1,
                    "format": "CD",
                    "tracks": [
                        {"position": 1, "title": "Angel", "length": 379000},
                        {"position": 2, "title": "Risingson", "length": 298000}
                    ]
                },
                {
                    "position": 2,
                    "format": "CD",
                    "tracks": [
                        {"position": 1, "title": "Angel (Dub)", "length": 400000}
                    ]
                }
            ]
        })
        .to_string()
        .as_bytes(),
    )
    .await;

    let mut found = Vec::new();
    lookup
        .find_album_tracklists_with_progress("Massive Attack", "Mezzanine", Some(2), |release| {
            found.push(release);
        })
        .await
        .unwrap();

    assert_eq!(found.len(), 2);
    // Exact local track count (2) is fetched first.
    assert_eq!(found[0].release_mbid, standard_id);
    assert_eq!(found[0].artist_credit, "Massive Attack");
    assert_eq!(found[0].disc_count, 1);
    assert_eq!(found[0].format.as_deref(), Some("12\" Vinyl"));
    assert_eq!(found[0].tracks.len(), 2);
    assert_eq!(found[0].tracks[0].track_number, 1);
    assert_eq!(found[0].tracks[0].duration_seconds, Some(379));
    assert_eq!(found[0].tracks[1].title, "Risingson");
    assert_eq!(found[0].tracks[1].duration_seconds, Some(298));

    assert_eq!(found[1].release_mbid, deluxe_id);
    assert_eq!(found[1].disc_count, 2);
    assert_eq!(found[1].format.as_deref(), Some("2×CD"));
    assert_eq!(found[1].disambiguation, "2-CD Deluxe");
    assert_eq!(found[1].tracks[2].disc_number, 2);
    assert_eq!(found[1].tracks[2].track_number, 1);
}
