//! The adapter between the catalog and the replication protocol: the
//! catalog's log seen as a `tape_replication::OpLog` (ADR 0002, rule 2:
//! protocol crates do not depend on storage crates).
//!
//! Not wired to a real network yet: there is no transport, discovery or
//! pairing. `tests` below replicates real catalogs over the simulated
//! network. [`crate::Library::replication_log`] gives the log of the open
//! library.

use tape_catalog::Catalog;
use tape_core::ops::{Clock, Operation};
use tape_replication::{LogError, OpLog, Page};

pub struct CatalogLog(Catalog);

impl CatalogLog {
    pub fn new(catalog: Catalog) -> Self {
        Self(catalog)
    }
}

fn log_error(error: tape_catalog::CatalogError) -> LogError {
    LogError(error.to_string())
}

impl OpLog for CatalogLog {
    async fn clock(&self) -> Result<Clock, LogError> {
        self.0.clock().await.map_err(log_error)
    }

    async fn missing_from(&self, known: &Clock, limit: usize) -> Result<Page, LogError> {
        let (operations, more) = self.0.missing_from(known, limit).await.map_err(log_error)?;
        Ok(Page { operations, more })
    }

    async fn append(&self, operations: Vec<Operation>) -> Result<(), LogError> {
        self.0.append(operations).await.map(drop).map_err(log_error)
    }
}

#[cfg(test)]
mod tests {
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
            duration_seconds: None,
            title: title.into(),
            artist: "Artist".into(),
            album: None,
            album_artist: None,
            track_number: None,
            disc_number: None,
            year: None,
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

        let tracks = laptop
            .register_tracks((0..5).map(|i| track(&format!("Song {i}"), i)).collect())
            .await
            .unwrap();
        let jazz = laptop.create_tag("jazz").await.unwrap();
        laptop.add_tag_to_tracks(&jazz, &tracks).await.unwrap();

        phone_sync.sync_with(&PeerId::from("laptop")).await.unwrap();
        tablet_sync.sync_with(&PeerId::from("phone")).await.unwrap();

        // Concurrent edits: the tablet untags a track it saw tagged, the
        // laptop tags it again (not seen by the tablet), the phone creates
        // another "jazz".
        tablet
            .remove_tag_from_track(&jazz, &tracks[0])
            .await
            .unwrap();
        tablet
            .remove_tag_from_track(&jazz, &tracks[1])
            .await
            .unwrap();
        laptop.add_tag_to_tracks(&jazz, &tracks[..1]).await.unwrap();
        phone.create_tag("jazz").await.unwrap();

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
}
