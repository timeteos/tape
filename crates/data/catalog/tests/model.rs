//! The SQL projection against the reference model (ADR 0001, consequences 1
//! to 3): random histories from `tape_catalog_model::random`, each device's
//! log appended to a fresh catalog in that device's own order, must give the
//! model's snapshot; and rebuilding the tables from the log must give the
//! same tables, column for column. Replay one seed with `CATALOG_SEED=<n>`.

mod common;

use common::{empty_catalog, snapshot};
use libsql::Connection;
use tape_catalog::Catalog;
use tape_catalog_model::random::Sim;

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

async fn check_device(
    seed: u64,
    label: &str,
    catalog: &Catalog,
    expected: &tape_catalog_model::Snapshot,
) {
    assert_eq!(
        &snapshot(catalog).await,
        expected,
        "seed {seed}: {label}: the catalog disagrees with the model"
    );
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
        check_device(seed, &format!("device {i}"), &catalog, &replica.snapshot()).await;
    }
    sim.sync_everyone();
    let replica = &sim.replicas[1];
    let catalog = empty_catalog(replica.device()).await;
    catalog.append(replica.log().to_vec()).await.unwrap();
    check_device(seed, "after full sync", &catalog, &replica.snapshot()).await;
    // Every device, its log in its own order, ends with the same rows, also
    // those the snapshot does not show (removed members).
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
/// shown: members, removed or not.
async fn replicated_rows(connection: &Connection) -> Vec<String> {
    let mut rows = connection
        .query(
            "SELECT id, key, name, name_v, removed FROM devices ORDER BY id",
            (),
        )
        .await
        .unwrap();
    let mut lines = Vec::new();
    while let Some(row) = rows.next().await.unwrap() {
        let values: Vec<String> = (0..row.column_count())
            .map(|i| format!("{:?}", row.get_value(i).unwrap()))
            .collect();
        lines.push(values.join(" | "));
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
