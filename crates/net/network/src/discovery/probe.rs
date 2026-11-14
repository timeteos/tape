//! Bounded retries for unrecognized beacons. No identity is sent by a probe.
use super::*;
use crate::identity::peer_id_of;
use crate::lan::LanNetwork;
use tape_core::ops::DeviceKey;
use tokio::time::Instant;

const RETRY: Duration = Duration::from_secs(30);
const CONCURRENCY: usize = 4;
const MAX_RETRY: Duration = Duration::from_secs(600);

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Candidate {
    secret: DiscoverySecret,
    name: String,
    address: SocketAddr,
}

struct Attempt {
    due: Instant,
    delay: Duration,
    in_flight: bool,
}

#[derive(Default)]
struct Schedule {
    attempted: HashMap<Candidate, Attempt>,
    deadline: Option<Instant>,
}

impl Schedule {
    fn next(&mut self, shared: &Shared, now: Instant, slots: usize) -> Vec<Candidate> {
        self.deadline = None;
        let state = lock(&shared.state);
        self.attempted.retain(|candidate, _| {
            state.secret == Some(candidate.secret)
                && state
                    .seen
                    .get(&candidate.name)
                    .is_some_and(|addresses| addresses.contains(&candidate.address))
        });
        let Some(secret) = state.secret else {
            return vec![];
        };
        let mut ready = Vec::new();
        for (name, addresses) in &state.seen {
            if unhex(name).is_none_or(|bytes| bytes.len() != NONCE_BYTES + TAG_BYTES)
                || recognize(name, &secret, [&shared.own]).is_some()
                || recognize(name, &secret, &state.members).is_some()
            {
                continue;
            }
            for address in addresses.iter().take(4) {
                let candidate = Candidate {
                    secret,
                    name: name.clone(),
                    address: *address,
                };
                if let Some(attempt) = self.attempted.get(&candidate) {
                    if attempt.in_flight {
                        continue;
                    }
                    if attempt.due > now {
                        if slots > 0 {
                            self.deadline =
                                Some(self.deadline.map_or(attempt.due, |d| d.min(attempt.due)));
                        }
                        continue;
                    }
                }
                ready.push(candidate);
            }
        }
        // Untried beacons first, then oldest attempts: a large batch must
        // not starve behind the same first four failed probes.
        ready.sort_by_key(|candidate| self.attempted.get(candidate).map(|a| a.due));
        ready.truncate(slots);
        for candidate in &ready {
            self.attempted
                .entry(candidate.clone())
                .or_insert(Attempt {
                    due: now,
                    delay: RETRY,
                    in_flight: false,
                })
                .in_flight = true;
        }
        ready
    }

    fn completed(&mut self, candidate: &Candidate, now: Instant) {
        if let Some(attempt) = self.attempted.get_mut(candidate) {
            attempt.in_flight = false;
            attempt.due = now + attempt.delay;
            attempt.delay = (attempt.delay * 2).min(MAX_RETRY);
        }
    }
}

/// A probe's verified key must also match its beacon, current library,
/// current announcement and removal policy. Results from old sessions are inert.
fn finish(shared: &Shared, candidate: &Candidate, key: DeviceKey) {
    let peer = peer_id_of(&key);
    let mut state = lock(&shared.state);
    if peer == shared.own
        || state.secret != Some(candidate.secret)
        || !state
            .seen
            .get(&candidate.name)
            .is_some_and(|addresses| addresses.contains(&candidate.address))
        || recognize(&candidate.name, &candidate.secret, [&peer]).is_none()
        || !shared
            .peers
            .remember_discovered(candidate.secret, key, candidate.address)
    {
        return;
    }
    if !state.members.contains(&peer) {
        state.members.push(peer.clone());
        state.members.sort();
    }
    let _ = shared.found.send(peer);
}

pub(super) async fn run(shared: Arc<Shared>, network: Arc<LanNetwork>) {
    let mut schedule = Schedule::default();
    let mut jobs = tokio::task::JoinSet::new();
    loop {
        for candidate in schedule.next(&shared, Instant::now(), CONCURRENCY - jobs.len()) {
            let network = network.clone();
            jobs.spawn(async move {
                let key = network.probe(candidate.address, candidate.secret).await;
                (candidate, key)
            });
        }
        let retry = async {
            match schedule.deadline {
                Some(deadline) => tokio::time::sleep_until(deadline).await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            _ = shared.changed.notified() => {}
            _ = retry => {}
            Some(result) = jobs.join_next(), if !jobs.is_empty() => {
                if let Ok((candidate, key)) = result {
                    schedule.completed(&candidate, Instant::now());
                    if let Some(key) = key { finish(&shared, &candidate, key); }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::identity::Identity;
    use crate::lan::MemoryPeers;

    const SECRET: DiscoverySecret = DiscoverySecret([27; 32]);

    fn fixture() -> (Shared, Arc<MemoryPeers>) {
        let peers = Arc::new(MemoryPeers::new());
        peers.set_secret(Some(SECRET));
        let shared = Shared::new(Identity::generate().unwrap().peer_id(), 1234, peers.clone());
        shared.set_library(Some(SECRET), vec![]);
        (shared, peers)
    }

    fn announce(shared: &Shared, key: DeviceKey, nonce: u8, port: u16) -> Candidate {
        let candidate = Candidate {
            secret: SECRET,
            name: beacon_name(&SECRET, &peer_id_of(&key), [nonce; NONCE_BYTES]),
            address: ([127, 0, 0, 1], port).into(),
        };
        shared.resolved(&candidate.name, vec![candidate.address]);
        candidate
    }

    /// Simulated time, loss, delayed responses and restarts. No sockets.
    #[test]
    fn delayed_probes_cannot_cross_library_switches_removals_or_address_changes() {
        let (shared, peers) = fixture();
        let identity = Identity::generate().unwrap();
        let wrong = Identity::generate().unwrap();
        let candidate = announce(&shared, identity.key(), 1, 4001);
        let mut found = shared.found.subscribe();
        finish(&shared, &candidate, wrong.key());
        assert!(found.try_recv().is_err());
        peers.forget(&identity.key());
        finish(&shared, &candidate, identity.key());
        assert!(found.try_recv().is_err());
        peers.trust(identity.key(), None);
        shared.set_library(Some(DiscoverySecret([9; 32])), vec![]);
        finish(&shared, &candidate, identity.key());
        assert!(found.try_recv().is_err());
        shared.set_library(Some(SECRET), vec![]);
        shared.resolved(&candidate.name, vec![([127, 0, 0, 1], 4002).into()]);
        finish(&shared, &candidate, identity.key());
        assert!(found.try_recv().is_err());
        let restarted = announce(&shared, identity.key(), 2, 4003);
        finish(&shared, &restarted, identity.key());
        assert_eq!(found.try_recv().unwrap(), identity.peer_id());
        assert_eq!(peers.known_key(&identity.peer_id()), Some(identity.key()));
        assert_eq!(
            peers.addresses(&identity.peer_id()),
            vec![restarted.address]
        );
    }

    #[test]
    fn simulated_loss_and_reordering_eventually_find_all_unknown_peers_without_starvation() {
        use rand::{SeedableRng, seq::SliceRandom};
        for seed in 0..8 {
            let (shared, peers) = fixture();
            let mut identities = HashMap::new();
            for i in 0..40 {
                let key = Identity::generate().unwrap().key();
                let candidate = announce(&shared, key, i, 4000 + u16::from(i));
                identities.insert(candidate.name, key);
            }
            let mut rng = rand::rngs::StdRng::seed_from_u64(seed);
            let mut schedule = Schedule::default();
            let now = Instant::now();
            for second in 0..100 {
                let time = now + Duration::from_secs(second);
                let mut batch = schedule.next(&shared, time, CONCURRENCY);
                assert!(batch.len() <= CONCURRENCY);
                batch.shuffle(&mut rng);
                // First attempts time out; later completions are reordered.
                for candidate in batch {
                    schedule.completed(&candidate, time);
                    if second >= 30 {
                        finish(&shared, &candidate, identities[&candidate.name]);
                    }
                }
                assert!(schedule.attempted.len() <= MAX_SEEN * 4);
            }
            assert!(
                identities
                    .values()
                    .all(|key| peers.known_key(&peer_id_of(key)) == Some(*key)),
                "seed {seed}"
            );
        }
    }

    #[test]
    fn probes_are_rate_limited_and_ignore_own_known_and_malformed_beacons() {
        let (shared, _) = fixture();
        let key = Identity::generate().unwrap().key();
        let candidate = announce(&shared, key, 1, 4001);
        shared.resolved("not a beacon", vec![candidate.address]);
        shared.resolved(
            &beacon_name(&SECRET, &shared.own, [2; 8]),
            vec![candidate.address],
        );
        let now = Instant::now();
        let mut schedule = Schedule::default();
        assert_eq!(schedule.next(&shared, now, 4), vec![candidate.clone()]);
        assert!(
            schedule.next(&shared, now + RETRY, 4).is_empty(),
            "in flight"
        );
        schedule.completed(&candidate, now);
        assert!(schedule.next(&shared, now + RETRY / 2, 4).is_empty());
        assert_eq!(
            schedule.next(&shared, now + RETRY, 4),
            vec![candidate.clone()]
        );
        shared.set_library(Some(SECRET), vec![peer_id_of(&key)]);
        assert!(schedule.next(&shared, now + RETRY * 2, 4).is_empty());
        shared.set_library(None, vec![]);
        assert!(schedule.next(&shared, now + RETRY * 3, 4).is_empty());
        assert!(schedule.attempted.is_empty());
    }

    #[test]
    fn simulated_repeated_failures_back_off_and_an_empty_library_has_no_deadline() {
        let (shared, _) = fixture();
        let candidate = announce(&shared, Identity::generate().unwrap().key(), 1, 4001);
        let mut schedule = Schedule::default();
        let mut now = Instant::now();
        for seconds in [30, 60, 120, 240, 480, 600, 600] {
            assert_eq!(schedule.next(&shared, now, 4), vec![candidate.clone()]);
            schedule.completed(&candidate, now);
            assert!(schedule.next(&shared, now, 4).is_empty());
            assert_eq!(schedule.deadline, Some(now + Duration::from_secs(seconds)));
            now += Duration::from_secs(seconds);
        }
        shared.set_library(None, vec![]);
        assert!(schedule.next(&shared, now, 4).is_empty());
        assert_eq!(schedule.deadline, None, "no periodic wakeup without work");
    }
}
