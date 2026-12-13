//! Timings of the catalog at the size of a large library. Ignored by
//! default (it takes minutes and its numbers depend on the machine); run it
//! with
//!
//! ```text
//! cargo test --release -p tape-catalog --test performance -- --ignored --nocapture
//! ```
//!
//! `PERF_SIZES=10000,50000` picks the library sizes. The libraries are
//! synthetic: about 12 tracks to an album, 8 albums to an artist, the first
//! track of each album with a cover.

mod common;

use std::time::{Duration, Instant};

use common::{config, tag_image};
use tape_catalog::Catalog;
use tape_core::ops::{self, DeviceId, NewTrack};
use tape_core::{
    AlbumGroupQuery, AlbumQuery, ArtistQuery, BlobId, TrackFilter, TrackQuery, TrackSort,
    TrackSortOrder,
};

const LAPTOP: DeviceId = DeviceId(0x1a);
const TRACKS_PER_ALBUM: usize = 12;
const ALBUMS_PER_ARTIST: usize = 8;

/// A deterministic stream of numbers.
struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        self.0 >> 33
    }
}

/// A made-up word of two or three syllables.
fn word(random: &mut Lcg) -> String {
    const SYLLABLES: [&str; 24] = [
        "ba", "ko", "ri", "tu", "men", "sol", "dra", "vi", "lo", "ne", "sha", "pet", "gor", "ul",
        "an", "mi", "tha", "ex", "fo", "zy", "ca", "hel", "or", "bri",
    ];
    let count = 2 + random.next() % 2;
    (0..count)
        .map(|_| SYLLABLES[(random.next() % SYLLABLES.len() as u64) as usize])
        .collect()
}

fn phrase(random: &mut Lcg, words: u64) -> String {
    (0..1 + random.next() % words)
        .map(|_| word(random))
        .collect::<Vec<_>>()
        .join(" ")
}

/// The tracks of one artist: every album's, with its cover on the first.
fn artist_tracks(artist: usize, random: &mut Lcg) -> Vec<NewTrack> {
    let name = format!("{} {artist}", phrase(random, 2));
    let mut tracks = Vec::new();
    for album in 0..ALBUMS_PER_ARTIST {
        let title = phrase(random, 3);
        for number in 0..TRACKS_PER_ALBUM {
            let mut blob = [0u8; 32];
            blob[..8].copy_from_slice(&(artist as u64).to_be_bytes());
            blob[8..16]
                .copy_from_slice(&((album * TRACKS_PER_ALBUM + number) as u64).to_be_bytes());
            let cover = (number == 0).then(|| {
                let mut cover = blob;
                cover[31] = 1;
                ops::Cover {
                    blob: ops::BlobId(cover),
                    size: 40_000,
                }
            });
            tracks.push(NewTrack {
                blob: ops::BlobId(blob),
                size: 4_000_000,
                duration_seconds: 120 + (random.next() % 300) as u32,
                title: phrase(random, 4),
                artists: ops::TrackArtists::new(
                    std::iter::once(name.clone())
                        // A third of the tracks feature a second artist of
                        // the neighbouring artists, one in five a third.
                        .chain((number % 3 == 0).then(|| format!("Guest {}", artist % 500)))
                        .chain((number % 5 == 0).then(|| format!("Other {}", artist % 70)))
                        .map(ops::TrackArtist::new)
                        .collect(),
                )
                .unwrap(),
                album: Some(format!("{title} {album}")),
                album_artist: None,
                album_artist_sort_name: None,
                track_number: Some(number as u32 + 1),
                disc_number: Some(1),
                year: Some(1980 + (random.next() % 40) as u32),
                lyrics: None,
                timed_lyrics: None,
                cover,
                loudness: None,
            });
        }
    }
    tracks
}

async fn timed<T>(label: &str, future: impl std::future::Future<Output = T>) -> (T, Duration) {
    let start = Instant::now();
    let value = future.await;
    let elapsed = start.elapsed();
    println!("    {label:<34} {:>9.2} ms", elapsed.as_secs_f64() * 1000.0);
    (value, elapsed)
}

async fn measure(size: usize) {
    let dir = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    println!("\n  {size} tracks");
    // `PERF_KEEP=1` leaves the database in `target/tmp/` to look at it.
    let kept = std::env::var("PERF_KEEP").is_ok();
    let catalog = Catalog::create(config(LAPTOP, dir.path().join("perf.db")))
        .await
        .unwrap();
    let mut random = Lcg(7);
    let per_artist = TRACKS_PER_ALBUM * ALBUMS_PER_ARTIST;
    let artists = size.div_ceil(per_artist);
    let start = Instant::now();
    let mut batch = Vec::new();
    let mut loaded = 0;
    for artist in 0..artists {
        batch.extend(artist_tracks(artist, &mut random));
        if batch.len() >= 10 * per_artist || artist + 1 == artists {
            loaded += batch.len();
            catalog
                .register_tracks(std::mem::take(&mut batch))
                .await
                .unwrap();
        }
    }
    println!(
        "    {:<34} {:>9.2} ms ({loaded} tracks, in batches of {})",
        "registering them all",
        start.elapsed().as_secs_f64() * 1000.0,
        10 * per_artist
    );

    let page = |sort: TrackSort| {
        TrackQuery::new()
            .sort_orders(vec![TrackSortOrder::new(sort, true)])
            .limit(200)
    };
    // A page of 200 for each first key alone.
    for (name, sort) in [
        ("title", TrackSort::Title),
        ("artist", TrackSort::Artist),
        ("album", TrackSort::Album),
        ("year", TrackSort::Year),
        ("duration", TrackSort::Duration),
        ("track number", TrackSort::TrackNumber),
    ] {
        timed(&format!("tracks, 200 by {name}"), async {
            catalog.tracks(page(sort)).await.unwrap()
        })
        .await;
        timed(&format!("track_view_rows, 200 by {name}"), async {
            catalog.track_view_rows(page(sort)).await.unwrap()
        })
        .await;
    }
    // What the track list shows by default.
    let default_list = TrackQuery::new()
        .sort_orders(
            [
                TrackSort::Artist,
                TrackSort::AlbumYear,
                TrackSort::Album,
                TrackSort::TrackNumber,
            ]
            .map(|sort| TrackSortOrder::new(sort, true)),
        )
        .limit(200);
    timed("track_view_rows, the default list", async {
        catalog.track_view_rows(default_list.clone()).await.unwrap()
    })
    .await;
    timed("tracks, the default list", async {
        catalog.tracks(default_list.clone()).await.unwrap()
    })
    .await;
    timed("album_groups, a page of 200", async {
        catalog
            .album_groups(AlbumGroupQuery::new().limit(200))
            .await
            .unwrap()
    })
    .await;
    timed("count_album_groups", async {
        catalog.count_album_groups(&TrackFilter::All).await.unwrap()
    })
    .await;
    timed("albums, a page of 200", async {
        catalog.albums(AlbumQuery::new().limit(200)).await.unwrap()
    })
    .await;
    timed("albums, all", async {
        catalog.albums(AlbumQuery::new()).await.unwrap()
    })
    .await;
    timed("artists, all", async {
        catalog.artists(ArtistQuery::new()).await.unwrap()
    })
    .await;
    timed("artists, local only, a page of 200", async {
        catalog
            .artists(ArtistQuery {
                filter: TrackFilter::local(),
                limit: Some(200),
                ..ArtistQuery::new()
            })
            .await
            .unwrap()
    })
    .await;
    timed("count_tracks", async {
        catalog.count_tracks(TrackFilter::All).await.unwrap()
    })
    .await;

    // An artist filter searches the slot indexes, one per slot, not the table.
    let guest = TrackFilter::artist("artist:Guest 7");
    timed("tracks of one artist (3rd slot too)", async {
        catalog
            .tracks(TrackQuery::new().filter(guest.clone()))
            .await
            .unwrap()
    })
    .await;
    timed("count_tracks of one artist", async {
        catalog.count_tracks(guest.clone()).await.unwrap()
    })
    .await;
    let plan = catalog.track_plan_for_tests(guest).await.unwrap();
    println!("    plan of an artist filter: {plan:#?}");
    assert!(
        plan.iter().any(|step| step.contains("MULTI-INDEX OR"))
            && (1..=8).all(|n| plan
                .iter()
                .any(|step| step.contains(&format!("idx_tracks_artist_id_{n}")))),
        "an artist filter must search the eight slot indexes: {plan:?}"
    );
    // The files of one artist, while downloads are active, read its tracks
    // by the slot indexes and never scan `tracks`.
    let plan = catalog
        .artist_files_plan_for_tests(&tape_core::ArtistId("artist:Guest 7".into()))
        .await
        .unwrap();
    println!("    plan of the files of one artist: {plan:#?}");
    assert!(
        (1..=8).all(|n| plan
            .iter()
            .any(|step| step.contains(&format!("idx_tracks_artist_id_{n}"))))
            && !plan.iter().any(|step| step.contains("SCAN tracks")),
        "the files of one artist must not scan tracks: {plan:?}"
    );
    timed("files(all)", async {
        catalog.files(TrackFilter::All).await.unwrap()
    })
    .await;

    // One word of the library's vocabulary, and a typo of it.
    let probe = word(&mut Lcg(99));
    let (found, _) = timed("search, 64 results", async {
        catalog.search(&probe, 64).await.unwrap()
    })
    .await;
    println!("    ({probe:?} finds {} results)", found.len());

    let mut one_album = artist_tracks(artists + 1, &mut random);
    one_album.truncate(TRACKS_PER_ALBUM);
    timed("write: one album of 12 tracks", async {
        catalog.register_tracks(one_album).await.unwrap()
    })
    .await;
    timed("write: a new tag on 12 tracks", async {
        let listed = catalog
            .tracks(TrackQuery::new().limit(12))
            .await
            .unwrap()
            .into_iter()
            .map(|track| track.id)
            .collect::<Vec<_>>();
        let tag = catalog.create_tag("perf", tag_image()).await.unwrap();
        catalog.add_tag_to_tracks(&tag, &listed).await.unwrap();
    })
    .await;

    // Writes that touch tracks but not their names, which the search index
    // might still pay for.
    let blobs: Vec<BlobId> = catalog
        .tracks(TrackQuery::new().limit(1_000))
        .await
        .unwrap()
        .into_iter()
        .map(|track| track.blob_id)
        .collect();
    timed("write: record_arrivals, 1,000 blobs", async {
        catalog.record_arrivals(Vec::new(), blobs).await.unwrap()
    })
    .await;
    let one = catalog.tracks(TrackQuery::new().limit(1)).await.unwrap();
    timed("write: record_play, one track", async {
        catalog.record_play(&one[0].id, 180).await.unwrap()
    })
    .await;

    timed("rebuild", async { catalog.rebuild().await.unwrap() }).await;
    drop(catalog);
    timed("reopen", async {
        Catalog::open(dir.path().join("perf.db")).await.unwrap()
    })
    .await;
    if kept {
        println!("    (kept in {})", dir.keep().display());
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "a benchmark: run it by hand, in release mode"]
async fn timings_of_a_large_library() {
    let sizes: Vec<usize> = std::env::var("PERF_SIZES")
        .unwrap_or_else(|_| "10000,50000".to_owned())
        .split(',')
        .filter_map(|size| size.trim().parse().ok())
        .collect();
    for size in sizes {
        measure(size).await;
    }
}

/// The write paths that replay many operations, with the search index live.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "a benchmark: run it by hand, in release mode"]
async fn timings_of_registering_and_replaying() {
    let dir = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let catalog = Catalog::create(config(LAPTOP, dir.path().join("a.db")))
        .await
        .unwrap();
    if std::env::var("PERF_NO_SEARCH_INDEX").is_ok() {
        // To see what the index costs: the same writes without it.
        catalog
            .connection_for_tests()
            .execute("DROP INDEX search_entries_fts", ())
            .await
            .unwrap();
    }
    let mut random = Lcg(11);
    let per_artist = TRACKS_PER_ALBUM * ALBUMS_PER_ARTIST;
    let mut thousand = Vec::new();
    let mut artist = 0;
    while thousand.len() < 1_000 {
        thousand.extend(artist_tracks(artist, &mut random));
        artist += 1;
    }
    thousand.truncate(1_000);
    println!();
    timed("register_tracks, 1,000 tracks", async {
        catalog.register_tracks(thousand).await.unwrap()
    })
    .await;

    // A peer's log of 10,000 tracks.
    let peer = Catalog::create(config(DeviceId(0x2b), dir.path().join("b.db")))
        .await
        .unwrap();
    let mut batch = Vec::new();
    for artist in 0..10_000usize.div_ceil(per_artist) {
        batch.extend(artist_tracks(1_000 + artist, &mut random));
    }
    batch.truncate(10_000);
    peer.register_tracks(batch).await.unwrap();
    let (operations, more) = peer
        .missing_from(&ops::Clock::new(), 100_000)
        .await
        .unwrap();
    assert!(!more);
    println!("    ({} operations in the peer's log)", operations.len());
    timed("append, a peer's log of 10,000 tracks", async {
        catalog.append(operations).await.unwrap()
    })
    .await;
    timed("rebuild, 11,000 tracks", async {
        catalog.rebuild().await.unwrap()
    })
    .await;
}
