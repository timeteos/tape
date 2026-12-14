//! Random histories: devices act and sync in random orders, then must all
//! show the same library. Replay one seed with `MODEL_SEED=<n>`.
//!
//! Two properties are checked for every seed:
//! - after everyone has synced with everyone, all snapshots are equal;
//! - applying the final set of operations to an empty library, in several
//!   random causal orders, always gives that same snapshot.

use std::collections::BTreeMap;

use tape_catalog_model::random::{Sim, replay};

const SEEDS: u64 = 300;

fn check_seed(seed: u64) -> BTreeMap<&'static str, usize> {
    let mut sim = Sim::new(seed);
    sim.run();
    sim.sync_everyone();

    let reference = sim.replicas[0].snapshot();
    for (i, replica) in sim.replicas.iter().enumerate() {
        assert_eq!(
            replica.applied(),
            sim.replicas[0].applied(),
            "seed {seed}: device {i} did not receive everything"
        );
        assert_eq!(
            replica.snapshot(),
            reference,
            "seed {seed}: device {i} diverged"
        );
        assert_eq!(
            replica.library().remote_storage(),
            sim.replicas[0].library().remote_storage(),
            "seed {seed}: device {i} disagrees on the reported files"
        );
    }
    let log = sim.replicas[0].log().to_vec();
    for round in 0..3 {
        let replayed = replay(&mut sim.rng, &log);
        assert_eq!(
            replayed.snapshot(),
            reference,
            "seed {seed}: replay {round} in another causal order diverged"
        );
        assert_eq!(
            replayed.remote_storage(),
            sim.replicas[0].library().remote_storage(),
            "seed {seed}: replay {round} in another causal order disagrees on the reported files"
        );
    }
    // Loudness sets and clears are among the field operations: counted apart.
    let loudness = log.iter().filter(|op| op.kind.is_loudness()).count();
    sim.written.insert("Loudness", loudness);
    sim.written
}

#[test]
fn every_device_converges_on_random_histories() {
    if let Some(seed) = std::env::var("MODEL_SEED")
        .ok()
        .and_then(|s| s.parse().ok())
    {
        check_seed(seed);
        return;
    }
    let mut totals: BTreeMap<&'static str, usize> = BTreeMap::new();
    for seed in 0..SEEDS {
        for (kind, count) in check_seed(seed) {
            *totals.entry(kind).or_default() += count;
        }
    }
    // Every kind of operation was exercised, or the test proves little.
    for kind in [
        "Observed",
        "RegisterTrack",
        "SetTrackField",
        "DeleteTrack",
        "RecordPlay",
        "SetArtistField",
        "RegisterTag",
        "SetTagField",
        "DeleteTag",
        "AddTagToTrack",
        "MoveTrackInTag",
        "RemoveTagFromTrack",
        "AddDevice",
        "DescribeDevice",
        "RemoveDevice",
        "InitializeDiscoverySecret",
        "AcquiredFiles",
        "ReleasedFiles",
        "Loudness",
    ] {
        assert!(
            totals.get(kind).copied().unwrap_or(0) > 50,
            "{kind} was rarely written: {totals:?}"
        );
    }
}
