use super::*;

async fn cache_response(lookup: &Lookup, url: &str, bytes: &[u8]) -> PathBuf {
    let path = lookup.cache.join(blake3::hash(url.as_bytes()).to_hex());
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
    let full_path = dir.path().join(blake3::hash(full_url.as_bytes()).to_hex());
    let mut candidates = Vec::new();
    lookup
        .find_covers_with_progress("Artist", "Album", |c| {
            assert!(
                !full_path.exists(),
                "search must not download the full image"
            );
            assert!(c.thumbnail_path.exists());
            candidates.push(c);
        })
        .await
        .unwrap();
    assert_eq!(candidates.len(), 1);
    assert_eq!(candidates[0].image_id, "42");
    assert!(!full_path.exists());
    cache_response(&lookup, &full_url, b"selected full source").await;
    let downloaded = lookup.download_cover(&candidates[0]).await.unwrap();
    assert_eq!(downloaded, full_path);
    assert_eq!(
        tokio::fs::read(downloaded).await.unwrap(),
        b"selected full source"
    );
    let mut invalid = candidates[0].clone();
    invalid.image_id = "../../evil".into();
    assert!(lookup.download_cover(&invalid).await.is_err());

    // A later edition failing must not hide a preview already published.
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
    let mut published = Vec::new();
    assert!(
        lookup
            .find_covers_with_progress("Artist", "Album", |c| published.push(c))
            .await
            .is_err()
    );
    assert_eq!(published.len(), 1);
    assert_eq!(published[0].release_mbid, id);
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
    ] {
        assert!(allowed(&Url::parse(url).unwrap()));
    }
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
    let path = dir
        .path()
        .join(blake3::hash(url.as_str().as_bytes()).to_hex());
    tokio::fs::write(&path, b"cached").await.unwrap();
    assert_eq!(
        lookup.cached(url.clone(), 100).await.unwrap(),
        Some(b"cached".to_vec())
    );
    tokio::fs::write(&path, b"").await.unwrap();
    assert_eq!(lookup.cached(url, 100).await.unwrap(), None);
}

#[tokio::test(start_paused = true)]
async fn pacer_separates_requests_and_waits_out_a_short_server_cooldown() {
    let start = Instant::now();
    let mut next = start;
    pace(&mut next).await.unwrap();
    pace(&mut next).await.unwrap();
    assert!(start.elapsed() >= Duration::from_millis(1100));
    next = Instant::now() + Duration::from_secs(20);
    let cooldown = Instant::now();
    pace(&mut next).await.unwrap();
    assert!(cooldown.elapsed() >= Duration::from_secs(20));
}

/// After a 429 with a one-hour Retry-After, a later search must fail at once
/// instead of showing "Searching…" for an hour, and keep the cooldown.
#[tokio::test]
async fn a_search_during_a_long_server_cooldown_fails_at_once_and_keeps_it() {
    let dir = tempfile::tempdir().unwrap();
    let lookup = Lookup::new(dir.path().into()).unwrap();
    let gate = GATE.get_or_init(|| Mutex::new(Instant::now()));
    let until = Instant::now() + Duration::from_secs(3600);
    *gate.lock().await = until;
    // Uncached: without the cooldown check this would wait, then go online.
    let result = tokio::time::timeout(
        Duration::from_secs(5),
        lookup.find_covers_with_progress("Cooldown artist", "Cooldown album", |_| {
            panic!("no candidate can be found during a cooldown")
        }),
    )
    .await
    .expect("the search must not wait for the cooldown");
    assert_eq!(result.unwrap_err(), BUSY);
    let mut next = gate.lock().await;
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
