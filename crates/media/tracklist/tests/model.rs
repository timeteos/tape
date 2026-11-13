//! The tracklist against a model that writes everything out: a `Vec` for
//! the tape, an index for the head. Thousands of random sequences of
//! operations; after each one, both must agree on everything that can be
//! read, and `upcoming` must be what the calls to `next` then return.
//!
//! Shuffles are the one thing the model does not compute: it checks that
//! the order the tracklist chose holds exactly the right tracks, and adopts
//! it.

use rand::rngs::StdRng;
use rand::{RngExt, SeedableRng};
use tape_tracklist::{Place, Repeat, Tracklist};

#[derive(Debug, Clone, Default)]
struct Model {
    tape: Vec<u32>,
    head: Option<usize>,
    added: Vec<u32>,
    list_start: Option<usize>,
    list: Vec<u32>,
    shuffled: bool,
    repeat: Repeat,
}

impl Model {
    fn at(&self) -> usize {
        self.head.map_or(0, |head| head + 1)
    }

    fn current(&self) -> Option<u32> {
        self.head.map(|head| self.tape[head])
    }

    fn insert(&mut self, at: usize, tracks: &[u32]) {
        self.tape.splice(at..at, tracks.iter().copied());
        if let Some(start) = &mut self.list_start
            && *start >= at
        {
            *start += tracks.len();
        }
    }

    fn removed(&mut self, at: usize) {
        if let Some(start) = &mut self.list_start
            && *start > at
        {
            *start -= 1;
        }
    }

    fn wrap(&self) -> Option<usize> {
        (self.repeat == Repeat::All)
            .then(|| self.list_start.unwrap_or(0))
            .filter(|wrap| *wrap < self.tape.len())
    }

    fn next(&mut self) -> Option<u32> {
        let at = self.at();
        if !self.added.is_empty() {
            let track = self.added.remove(0);
            self.insert(at, &[track]);
            self.head = Some(at);
        } else if at < self.tape.len() {
            self.head = Some(at);
        } else {
            self.head = Some(self.wrap()?);
        }
        self.current()
    }

    fn upcoming(&self, n: usize) -> Vec<u32> {
        let mut model = self.clone();
        (0..n).map_while(|_| model.next()).collect()
    }

    fn is_ahead(&self, position: usize) -> bool {
        position >= self.at() && position < self.tape.len()
    }

    fn forget(&mut self, track: u32) {
        self.added.retain(|added| *added != track);
        let mut position = 0;
        while position < self.tape.len() {
            if self.tape[position] != track {
                position += 1;
                continue;
            }
            self.tape.remove(position);
            self.removed(position);
            if let Some(head) = self.head
                && position < head
            {
                self.head = Some(head - 1);
            }
        }
        let len = self.tape.len();
        if len == 0 {
            self.head = None;
            self.list_start = None;
            self.list.clear();
        } else if self.head.is_some_and(|head| head >= len) {
            self.head = Some(len - 1);
        }
        if self.list_start.is_some_and(|start| start >= len) {
            // The list is gone, and its order with it.
            self.list_start = None;
            self.list.clear();
        }
    }
}

/// The tracks ahead of the head in `tracklist`, checked to be `expected`
/// in some order, become the model's.
fn adopt_shuffle(model: &mut Model, tracklist: &Tracklist<u32>, mut expected: Vec<u32>) {
    let at = model.at();
    let mut chosen = tracklist.entries(at..tracklist.len());
    model.tape.truncate(at);
    model.tape.extend_from_slice(&chosen);
    chosen.sort_unstable();
    expected.sort_unstable();
    assert_eq!(chosen, expected, "a shuffle lost or added tracks");
}

fn agree(model: &Model, tracklist: &Tracklist<u32>, step: &str) {
    assert_eq!(tracklist.len(), model.tape.len(), "{step}: length");
    assert_eq!(
        tracklist.entries(0..tracklist.len()),
        model.tape,
        "{step}: tape"
    );
    assert_eq!(tracklist.head(), model.head, "{step}: head");
    assert_eq!(tracklist.current(), model.current(), "{step}: current");
    assert_eq!(
        tracklist.added_entries(0..tracklist.added_len()),
        model.added.as_slice(),
        "{step}: added"
    );
    assert_eq!(tracklist.shuffled(), model.shuffled, "{step}: shuffled");
    let n = model.tape.len() + model.added.len() + 3;
    assert_eq!(tracklist.upcoming(n), model.upcoming(n), "{step}: upcoming");
    assert_eq!(
        tracklist.recent(4),
        model
            .head
            .map_or(Vec::new(), |head| model.tape[head.saturating_sub(4)..head]
                .iter()
                .rev()
                .copied()
                .collect()),
        "{step}: recent"
    );
    // `find` gives the first place of each track: the added tracks, then the
    // tape from just after the head, then from its start.
    let at = model.at();
    let order: Vec<usize> = (at..model.tape.len())
        .chain(0..at.min(model.tape.len()))
        .collect();
    // A few: the tracks around the head, the added ones, one absent.
    let mut values: Vec<u32> = model.tape[at.saturating_sub(2)..]
        .iter()
        .take(4)
        .chain(model.added.iter().take(2))
        .chain(model.tape.first())
        .copied()
        .collect();
    values.push(9999);
    for value in values {
        let expected = model
            .added
            .iter()
            .position(|added| *added == value)
            .map(Place::Added)
            .or_else(|| {
                order
                    .iter()
                    .find(|p| model.tape[**p] == value)
                    .map(|p| Place::Tape(*p))
            });
        assert_eq!(tracklist.find(value), expected, "{step}: find({value})");
    }
}

/// A list of tracks, distinct as a view of the library gives them, or not
/// (one time in ten).
fn random_list(rng: &mut StdRng) -> Vec<u32> {
    if rng.random_bool(0.1) {
        let len = rng.random_range(0..10);
        return (0..len).map(|_| rng.random_range(0..4)).collect();
    }
    let len = if rng.random_bool(0.1) {
        rng.random_range(0..300)
    } else {
        rng.random_range(0..12)
    };
    let mut tracks: Vec<u32> = (0..60).collect();
    let mut list = Vec::with_capacity(len);
    for _ in 0..len {
        let index = rng.random_range(0..tracks.len().max(1));
        if tracks.is_empty() {
            list.push(1000 + list.len() as u32);
        } else {
            list.push(tracks.swap_remove(index));
        }
    }
    list
}

fn step(rng: &mut StdRng, model: &mut Model, tracklist: &mut Tracklist<u32>) -> String {
    let len = model.tape.len();
    let any_position = |rng: &mut StdRng| rng.random_range(0..len + 2);
    match rng.random_range(0..19) {
        0 | 1 => {
            let list = random_list(rng);
            let start = rng.random_range(0..list.len() + 1);
            let shuffle = rng.random_bool(0.4).then(|| rng.random::<u64>());
            let got = tracklist.play_list(list.clone(), start, shuffle);
            if start >= list.len() {
                assert_eq!(got, None);
                return format!("play_list({list:?}, {start}) refused");
            }
            model.tape.clear();
            model.added.clear();
            model.list_start = Some(0);
            model.list = list.clone();
            model.shuffled = shuffle.is_some();
            match shuffle {
                None => {
                    model.tape = list.clone();
                    model.head = Some(start);
                }
                Some(_) => {
                    let mut actual = tracklist.entries(0..tracklist.len());
                    let mut expected = list.clone();
                    actual.sort_unstable();
                    expected.sort_unstable();
                    assert_eq!(actual, expected);
                    model.tape = tracklist.entries(0..tracklist.len());
                    model.head = Some(0);
                }
            }
            assert_eq!(got, model.current());
            format!("play_list({list:?}, {start}, {shuffle:?})")
        }
        2 => {
            let track = rng.random_range(0..70);
            tracklist.play_track(track);
            let at = model.at();
            model.insert(at, &[track]);
            model.head = Some(at);
            format!("play_track({track})")
        }
        3..=5 => {
            assert_eq!(tracklist.next(), model.next());
            "next".to_owned()
        }
        6 => {
            let expected = model.head.filter(|head| *head > 0).map(|head| {
                model.head = Some(head - 1);
                model.tape[head - 1]
            });
            assert_eq!(tracklist.previous(), expected);
            "previous".to_owned()
        }
        7 => {
            let position = any_position(rng);
            let expected = (position < len).then(|| {
                model.head = Some(position);
                model.tape[position]
            });
            assert_eq!(tracklist.jump(position), expected);
            format!("jump({position})")
        }
        8 => {
            let index = rng.random_range(0..model.added.len() + 2);
            let expected = (index < model.added.len()).then(|| {
                let played: Vec<u32> = model.added.drain(..=index).collect();
                let at = model.at();
                model.insert(at, &played);
                model.head = Some(at + index);
                played[index]
            });
            assert_eq!(tracklist.jump_added(index), expected);
            format!("jump_added({index})")
        }
        9 | 10 => {
            let tracks: Vec<u32> = (0..rng.random_range(0..4))
                .map(|_| rng.random_range(0..70))
                .collect();
            if rng.random_bool(0.5) {
                tracklist.play_next(&tracks);
                model.added.splice(0..0, tracks.iter().copied());
                format!("play_next({tracks:?})")
            } else {
                tracklist.add_to_queue(&tracks);
                model.added.extend_from_slice(&tracks);
                format!("add_to_queue({tracks:?})")
            }
        }
        11 => {
            let (a, b) = (any_position(rng), any_position(rng));
            let ok = a < len && b < len && Some(a) != model.head && Some(b) != model.head;
            if ok {
                model.tape.swap(a, b);
            }
            assert_eq!(tracklist.swap(a, b), ok);
            format!("swap({a}, {b})")
        }
        12 => {
            let position = any_position(rng);
            let expected = model.is_ahead(position).then(|| {
                let track = model.tape.remove(position);
                model.removed(position);
                track
            });
            assert_eq!(tracklist.remove(position), expected);
            format!("remove({position})")
        }
        13 => {
            let n = model.added.len() + 1;
            let (a, b) = (rng.random_range(0..n), rng.random_range(0..n));
            let ok = a < model.added.len() && b < model.added.len();
            if ok {
                model.added.swap(a, b);
            }
            assert_eq!(tracklist.swap_added(a, b), ok);
            let index = rng.random_range(0..n);
            let expected = (index < model.added.len()).then(|| model.added.remove(index));
            assert_eq!(tracklist.remove_added(index), expected);
            format!("swap_added({a}, {b}), remove_added({index})")
        }
        14 => {
            if rng.random_bool(0.2) {
                tracklist.clear();
                *model = Model {
                    repeat: model.repeat,
                    ..Model::default()
                };
                "clear".to_owned()
            } else {
                tracklist.clear_added();
                model.added.clear();
                "clear_added".to_owned()
            }
        }
        15 => {
            // A track of the tape or of the added ones, mostly.
            let candidates: Vec<u32> = model.tape.iter().chain(&model.added).copied().collect();
            let track = if candidates.is_empty() || rng.random_bool(0.1) {
                rng.random_range(0..70)
            } else {
                candidates[rng.random_range(0..candidates.len())]
            };
            if rng.random_bool(0.3) {
                // Every track of the same tens, through a predicate.
                let tens = track / 10;
                tracklist.forget_matching(|t| *t / 10 == tens);
                for value in tens * 10..tens * 10 + 10 {
                    model.forget(value);
                }
                return format!("forget_matching(tens of {track})");
            }
            tracklist.forget(track);
            model.forget(track);
            format!("forget({track})")
        }
        16 => {
            let seed = rng.random::<u64>();
            tracklist.set_shuffle(Some(seed));
            let at = model.at();
            let ahead = model.tape[at..].to_vec();
            model.shuffled = true;
            adopt_shuffle(model, tracklist, ahead);
            format!("set_shuffle({seed})")
        }
        17 => {
            tracklist.set_shuffle(None);
            // Each track of the list at its place; a track the list holds
            // twice takes its places in turn (whichever copy: they are the
            // same).
            let at = model.at();
            let ahead = model.tape.split_off(at);
            let mut taken = vec![false; model.list.len()];
            let mut keyed: Vec<(Option<usize>, u32)> = ahead
                .into_iter()
                .map(|track| {
                    let place = (0..model.list.len())
                        .find(|index| !taken[*index] && model.list[*index] == track);
                    if let Some(index) = place {
                        taken[index] = true;
                    }
                    (place, track)
                })
                .collect();
            keyed.sort_by_key(|(place, _)| *place);
            model.tape.extend(keyed.into_iter().map(|(_, track)| track));
            model.shuffled = false;
            "set_shuffle(None)".to_owned()
        }
        _ => {
            let repeat = [Repeat::Off, Repeat::All, Repeat::One][rng.random_range(0..3)];
            tracklist.set_repeat(repeat);
            model.repeat = repeat;
            format!("set_repeat({repeat:?})")
        }
    }
}

#[test]
fn the_tracklist_agrees_with_the_model() {
    for seed in 0..3_000u64 {
        let mut rng = StdRng::seed_from_u64(seed);
        let mut model = Model::default();
        let mut tracklist = Tracklist::new();
        let mut steps = Vec::new();
        for _ in 0..60 {
            let version = tracklist.version();
            let before = (
                tracklist.entries(0..tracklist.len()),
                tracklist.head(),
                tracklist.added_entries(0..tracklist.added_len()).to_vec(),
                tracklist.repeat(),
                tracklist.shuffled(),
            );
            steps.push(step(&mut rng, &mut model, &mut tracklist));
            let after = (
                tracklist.entries(0..tracklist.len()),
                tracklist.head(),
                tracklist.added_entries(0..tracklist.added_len()).to_vec(),
                tracklist.repeat(),
                tracklist.shuffled(),
            );
            let context = format!("seed {seed}, after {steps:?}");
            agree(&model, &tracklist, &context);
            if before != after {
                assert!(
                    tracklist.version() > version,
                    "{context}: version did not change"
                );
            }
        }
        // What `upcoming` announces is what `next` plays.
        let mut ahead = tracklist.clone();
        let played: Vec<u32> = (0..6).map_while(|_| ahead.next()).collect();
        assert_eq!(
            played,
            tracklist.upcoming(6),
            "seed {seed}: upcoming is not what plays"
        );
    }
}
