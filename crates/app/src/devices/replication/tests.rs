use std::sync::Arc;

use tape_catalog::{CatalogConfig, Tag};
use tape_core::ops::{BlobId, DeviceId, NewTrack};
use tape_core::{TagQuery, TrackFilter, TrackQuery};
use tape_network::PeerId;
use tape_network::sim::{SimConfig, SimNetwork};
use tape_replication::{LibraryId, Replicator, ReplicatorConfig};

use super::*;

async fn device(
    net: &SimNetwork,
    name: &str,
    id: u64,
) -> (
    Catalog,
    Arc<Replicator<CatalogLog, tape_network::sim::SimNode>>,
) {
    let catalog = Catalog::create(CatalogConfig {
        db_path: ":memory:".into(),
        device_id: DeviceId(id),
        device_key: {
            let mut key = [id as u8; 33];
            key[0] = 0x02;
            tape_core::ops::DeviceKey(key)
        },
        device_name: name.into(),
        library_id: "lib".into(),
        library_name: "Library".into(),
    })
    .await
    .unwrap();
    let replicator = Arc::new(
        Replicator::new(
            LibraryId::from("lib"),
            Arc::new(CatalogLog(catalog.clone())),
            Arc::new(net.add_node(name)),
        )
        .with_config(ReplicatorConfig { page_size: 3 }),
    );
    replicator.start_server();
    (catalog, replicator)
}

fn track(title: &str, blob: u8) -> NewTrack {
    NewTrack {
        blob: BlobId([blob; 32]),
        size: 1,
        duration_seconds: 180,
        title: title.into(),
        artist: "Artist".into(),
        album: None,
        album_artist: None,
        artist_sort_name: None,
        album_artist_sort_name: None,
        track_number: None,
        disc_number: None,
        year: None,
        lyrics: None,
        timed_lyrics: None,
        cover: None,
        loudness: None,
    }
}

async fn tag_names(catalog: &Catalog) -> Vec<String> {
    let mut names: Vec<String> = catalog
        .tags(TagQuery::new())
        .await
        .unwrap()
        .into_iter()
        .map(|tag: Tag| tag.display_name)
        .collect();
    names.sort();
    names
}

/// Three SQLite catalogs over a lossy simulated network: the laptop
/// edits, the phone only syncs with the laptop, the tablet only with
/// the phone. Everything converges, untags included.
#[tokio::test]
async fn catalogs_replicate_through_the_protocol() {
    let net = SimNetwork::new(7, SimConfig::RELIABLE);
    let (laptop, laptop_sync) = device(&net, "laptop", 1).await;
    let (phone, phone_sync) = device(&net, "phone", 2).await;
    let (tablet, tablet_sync) = device(&net, "tablet", 3).await;

    let mut songs: Vec<_> = (0..5).map(|i| track(&format!("Song {i}"), i)).collect();
    let lyrics = "Synthetic first line\n\nDernière ligne";
    let timed_lyrics = tape_core::lyrics::TimedLyrics {
        unit: tape_core::lyrics::LyricTimeUnit::Milliseconds,
        cues: vec![tape_core::lyrics::LyricCue {
            timestamp: 125,
            text: "Synthetic first line".into(),
        }],
    };
    songs[0].lyrics = Some(lyrics.into());
    songs[0].timed_lyrics = Some(timed_lyrics.clone());
    let tracks = laptop.register_tracks(songs).await.unwrap();
    let jazz = laptop
        .create_tag("jazz", crate::tests::test_cover())
        .await
        .unwrap();
    laptop.add_tag_to_tracks(&jazz, &tracks).await.unwrap();

    phone_sync.sync_with(&PeerId::from("laptop")).await.unwrap();
    tablet_sync.sync_with(&PeerId::from("phone")).await.unwrap();

    // Concurrent edits: the tablet untags a track it saw tagged, the
    // laptop tags it again (not seen by the tablet), the phone creates
    // another "jazz".
    tablet
        .remove_tag_from_tracks(&jazz, std::slice::from_ref(&tracks[0]))
        .await
        .unwrap();
    tablet
        .remove_tag_from_tracks(&jazz, std::slice::from_ref(&tracks[1]))
        .await
        .unwrap();
    // Re-tag after a local untag: adding an already tagged track is now a no-op.
    laptop
        .remove_tag_from_tracks(&jazz, std::slice::from_ref(&tracks[0]))
        .await
        .unwrap();
    laptop.add_tag_to_tracks(&jazz, &tracks[..1]).await.unwrap();
    phone
        .create_tag("jazz", crate::tests::test_cover())
        .await
        .unwrap();

    // Lossy rounds until everyone converges through the chain.
    net.set_config(SimConfig {
        request_loss: 0.2,
        response_loss: 0.2,
        duplication: 0.2,
    });
    for _ in 0..10 {
        let _ = tablet_sync.sync_with(&PeerId::from("phone")).await;
        let _ = phone_sync.sync_with(&PeerId::from("laptop")).await;
    }
    net.set_config(SimConfig::RELIABLE);
    tablet_sync.sync_with(&PeerId::from("phone")).await.unwrap();
    phone_sync.sync_with(&PeerId::from("laptop")).await.unwrap();
    tablet_sync.sync_with(&PeerId::from("phone")).await.unwrap();
    let _ = laptop_sync;

    let clock = laptop.clock().await.unwrap();
    assert_eq!(phone.clock().await.unwrap(), clock);
    assert_eq!(tablet.clock().await.unwrap(), clock);
    for catalog in [&laptop, &phone, &tablet] {
        let tracks = catalog.tracks(TrackQuery::new()).await.unwrap();
        let song = tracks.iter().find(|track| track.title == "Song 0").unwrap();
        assert_eq!(song.lyrics.as_deref(), Some(lyrics));
        assert_eq!(song.timed_lyrics.as_ref(), Some(&timed_lyrics));
        // Track 0: the laptop's new addition survives the untag; track 1
        // is untagged; tracks 2..5 keep the tag.
        let tagged = catalog
            .tracks(TrackQuery::new().filter(TrackFilter::has_tag(jazz.clone())))
            .await
            .unwrap();
        let mut titles: Vec<_> = tagged.into_iter().map(|track| track.title).collect();
        titles.sort();
        assert_eq!(titles, vec!["Song 0", "Song 2", "Song 3", "Song 4"]);
        assert_eq!(tag_names(catalog).await, vec!["jazz", "jazz - 1"]);
    }
}
