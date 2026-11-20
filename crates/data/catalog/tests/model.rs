//! The SQL projection against the reference model (ADR 0001, section 1):
//! random histories from `tape_catalog_model::random`, each device's log
//! appended to a fresh catalog in that device's own order, must give the
//! model's snapshot; and rebuilding the tables from the log must give the
//! same tables, column for column. Replay one seed with `CATALOG_SEED=<n>`.

mod common;

use std::collections::BTreeSet;

use common::{availability, empty_catalog, snapshot};
use tape_catalog::Catalog;
use tape_catalog_model::Library;
use tape_catalog_model::random::Sim;
use tape_core::ops::{self, DeviceId};
use turso::Connection;

const SEEDS: u64 = 40;

/// Every row of the projected tables, as text, sorted.
async fn dump(connection: &Connection) -> Vec<String> {
    let mut lines = Vec::new();
    for table in tape_catalog::schema::PROJECTION_TABLES {
        let mut rows = connection
            .query(&format!("SELECT * FROM {table}"), ())
            .await
            .unwrap();
        while let Some(row) = rows.next().await.unwrap() {
            let values: Vec<String> = (0..row.column_count())
                .map(|i| format!("{:?}", row.get_value(i).unwrap()))
                .collect();
            lines.push(format!("{table}: {}", values.join(" | ")));
        }
    }
    lines.sort();
    lines
}

/// The `remote_storage` rows.
async fn remote_storage(connection: &Connection) -> BTreeSet<(ops::BlobId, DeviceId)> {
    let mut rows = connection
        .query("SELECT blob_id, device FROM remote_storage", ())
        .await
        .unwrap();
    let mut set = BTreeSet::new();
    while let Some(row) = rows.next().await.unwrap() {
        let blob: String = row.get(0).unwrap();
        let blob = ops::BlobId::parse_text(&blob).unwrap();
        set.insert((blob, DeviceId(row.get::<i64>(1).unwrap() as u64)));
    }
    set
}

/// `tracks.availability` is the model's answer for the catalog's own device.
async fn check_reports(
    seed: u64,
    label: &str,
    catalog: &Catalog,
    device: DeviceId,
    model: &Library,
) {
    assert_eq!(
        &remote_storage(catalog.connection_for_tests()).await,
        model.remote_storage(),
        "seed {seed}: {label}: remote_storage disagrees with the model"
    );
    let expected = availability(catalog)
        .await
        .into_keys()
        .map(|track| (track, model.is_local(track, device).unwrap()))
        .collect();
    assert_eq!(
        availability(catalog).await,
        expected,
        "seed {seed}: {label}: availability disagrees with the model"
    );
}

async fn check_device(
    seed: u64,
    label: &str,
    catalog: &Catalog,
    device: DeviceId,
    model: &Library,
) {
    let expected = &model.snapshot();
    assert_eq!(
        &snapshot(catalog).await,
        expected,
        "seed {seed}: {label}: the catalog disagrees with the model"
    );
    check_reports(seed, label, catalog, device, model).await;
    let connection = catalog.connection_for_tests();
    let incremental = dump(connection).await;
    catalog.rebuild().await.unwrap();
    assert_eq!(
        dump(connection).await,
        incremental,
        "seed {seed}: {label}: rebuilding from the log changed the tables"
    );
}

async fn check_seed(seed: u64) {
    let mut sim = Sim::new(seed);
    sim.run();
    // Devices have only partly synced: each log is a different history, in
    // a different causal order.
    for (i, replica) in sim.replicas.iter().enumerate() {
        let catalog = empty_catalog(replica.device()).await;
        let log = replica.log().to_vec();
        // Applied in a few batches, as pages from the protocol would be.
        for page in log.chunks(1 + (seed as usize % 7)) {
            catalog.append(page.to_vec()).await.unwrap();
        }
        let label = format!("device {i}");
        check_device(seed, &label, &catalog, replica.device(), replica.library()).await;
    }
    sim.sync_everyone();
    let replica = &sim.replicas[1];
    let catalog = empty_catalog(replica.device()).await;
    catalog.append(replica.log().to_vec()).await.unwrap();
    let device = replica.device();
    check_device(seed, "after full sync", &catalog, device, replica.library()).await;
    // Every device, its log in its own order, ends with the same rows, also
    // those the snapshot does not show (removed members, reports of removed
    // devices). `tracks.availability` is left out: it is the device's own.
    let mut first: Option<Vec<String>> = None;
    for (i, replica) in sim.replicas.iter().enumerate() {
        let catalog = empty_catalog(replica.device()).await;
        catalog.append(replica.log().to_vec()).await.unwrap();
        let rows = replicated_rows(catalog.connection_for_tests()).await;
        match &first {
            None => first = Some(rows),
            Some(first) => assert_eq!(
                &rows, first,
                "seed {seed}: device {i} disagrees with device 0 after a full sync"
            ),
        }
    }
}

/// The replicated columns of the tables where a row can stay without being
/// shown: members, removed or not, and reported files.
async fn replicated_rows(connection: &Connection) -> Vec<String> {
    let mut lines = Vec::new();
    for query in [
        "SELECT id, key, name, name_v, removed, platform FROM devices ORDER BY id",
        "SELECT blob_id, device FROM remote_storage ORDER BY blob_id, device",
    ] {
        let mut rows = connection.query(query, ()).await.unwrap();
        while let Some(row) = rows.next().await.unwrap() {
            let values: Vec<String> = (0..row.column_count())
                .map(|i| format!("{:?}", row.get_value(i).unwrap()))
                .collect();
            lines.push(values.join(" | "));
        }
    }
    lines
}

#[tokio::test]
async fn the_catalog_agrees_with_the_model_on_random_histories() {
    if let Some(seed) = std::env::var("CATALOG_SEED")
        .ok()
        .and_then(|s| s.parse().ok())
    {
        check_seed(seed).await;
        return;
    }
    for seed in 0..SEEDS {
        check_seed(seed).await;
    }
}
