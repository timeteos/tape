//! The tracklist against a model that writes everything out: a `Vec` for
//! the unified tape, `head`, and `queue_end`. Thousands of random sequences of
//! operations; after each one, both must agree on everything that can be read,
//! and `upcoming` must be what the calls to `next` then return.

use rand::rngs::StdRng;
use rand::{RngExt, SeedableRng};
use tape_tracklist::{Repeat, Tracklist};

#[derive(Debug, Clone, Default)]
struct Model {
    tape: Vec<u32>,
    head: Option<usize>,
    queue_end: usize,
    repeat: Repeat,
}

impl Model {
    fn at(&self) -> usize {
        self.head.map_or(0, |head| head + 1)
    }

    fn normalize_queue_end(&mut self) {
        if self.queue_end <= self.at() {
            self.queue_end = 0;
        }
    }

    fn current(&self) -> Option<u32> {
        self.head.map(|head| self.tape[head])
    }

    fn history_len(&self) -> usize {
        self.head.unwrap_or(0)
    }

    fn queue_len(&self) -> usize {
        self.queue_end.saturating_sub(self.at())
    }

    fn upcoming_len(&self) -> usize {
        self.tape
            .len()
            .saturating_sub(self.queue_end.max(self.at()))
    }

    fn insert(&mut self, at: usize, tracks: &[u32]) {
        self.tape.splice(at..at, tracks.iter().copied());
    }

    fn removed(&mut self, at: usize) {
        if let Some(head) = self.head
            && at < head
        {
            self.head = Some(head - 1);
        }
        if self.queue_end > at {
            self.queue_end -= 1;
        }
        self.normalize_queue_end();
    }

    /// Written out: take the entry out, put it in, and say where the
    /// current entry and the Queue's end are, in plain index arithmetic.
    fn move_entry(&mut self, from: usize, to: usize, queued: bool) -> bool {
        let len = self.tape.len();
        if from >= len || to >= len || Some(from) == self.head {
            return false;
        }
        let mut tape = self.tape.clone();
        let track = tape.remove(from);
        // The current track and the first track past the Queue, by identity
        // of index in the shortened tape.
        let head = self
            .head
            .map(|head| if from < head { head - 1 } else { head });
        let end = self.queue_end.max(self.at());
        let mut end = if from < end { end - 1 } else { end };
        let after_head = head.map_or(0, |head| head + 1);
        let into_history = head.is_some_and(|head| to <= head);
        let allowed = if into_history {
            !queued
        } else if queued {
            to >= after_head && to <= end
        } else {
            to >= end
        };
        if !allowed {
            return false;
        }
        tape.insert(to, track);
        self.tape = tape;
        self.head = head.map(|head| if to <= head { head + 1 } else { head });
        if to < end || (queued && to == end) {
            end += 1;
        }
        self.queue_end = end;
        self.normalize_queue_end();
        true
    }

    fn next(&mut self) -> Option<u32> {
        let at = self.at();
        if at < self.tape.len() {
            self.head = Some(at);
        } else if self.repeat == Repeat::All && !self.tape.is_empty() {
            self.head = Some(0);
        } else {
            return None;
        }
        self.normalize_queue_end();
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
        let mut position = 0;
        while position < self.tape.len() {
            if self.tape[position] != track {
                position += 1;
                continue;
            }
            self.tape.remove(position);
            if position < self.queue_end {
                self.queue_end -= 1;
            }
            if let Some(head) = self.head
                && position < head
            {
                self.head = Some(head - 1);
            }
        }
        let len = self.tape.len();
        if len == 0 {
            self.head = None;
        } else if self.head.is_some_and(|head| head >= len) {
            self.head = Some(len - 1);
        }
        self.normalize_queue_end();
    }
}

fn agree(model: &Model, tracklist: &Tracklist<u32>, step: &str) {
    assert_eq!(tracklist.len(), model.tape.len(), "{step}: length");
    assert_eq!(
        tracklist.read(0..tracklist.len()),
        model.tape,
        "{step}: tape"
    );
    assert_eq!(tracklist.head(), model.head, "{step}: head");
    assert_eq!(tracklist.current(), model.current(), "{step}: current");
    assert_eq!(
        tracklist.history_len(),
        model.history_len(),
        "{step}: history_len"
    );
    assert_eq!(
        tracklist.queue_len(),
        model.queue_len(),
        "{step}: queue_len"
    );
    assert_eq!(
        tracklist.upcoming_len(),
        model.upcoming_len(),
        "{step}: upcoming_len"
    );
    assert_eq!(
        tracklist.read_history(0..tracklist.history_len()),
        &model.tape[0..model.history_len()],
        "{step}: read_history"
    );
    let q_start = model.at().min(model.tape.len());
    let q_end = model.queue_end.max(q_start).min(model.tape.len());
    assert_eq!(
        tracklist.read_queue(0..tracklist.queue_len()),
        &model.tape[q_start..q_end],
        "{step}: read_queue"
    );
    assert_eq!(
        tracklist.read_upcoming(0..tracklist.upcoming_len()),
        &model.tape[q_end..],
        "{step}: read_upcoming"
    );
    assert_eq!(
        tracklist.has_upcoming(),
        model.at() < model.tape.len(),
        "{step}: has_upcoming"
    );
    let n = model.tape.len() + 3;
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
}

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
    match rng.random_range(0..17) {
        0 | 1 => {
            let list = random_list(rng);
            let start = rng.random_range(0..list.len() + 1);
            let shuffle = rng.random_bool(0.4).then(|| rng.random::<u64>());
            let got = tracklist.create_list(list.clone(), start, shuffle);
            if start >= list.len() {
                assert_eq!(got, None);
                return format!("create_list({list:?}, {start}) refused");
            }
            model.tape.clear();
            model.queue_end = 0;
            match shuffle {
                None => {
                    model.tape = list.clone();
                    model.head = Some(start);
                }
                Some(_) => {
                    let mut actual = tracklist.read(0..tracklist.len());
                    let mut expected = list.clone();
                    actual.sort_unstable();
                    expected.sort_unstable();
                    assert_eq!(actual, expected);
                    model.tape = tracklist.read(0..tracklist.len());
                    model.head = Some(0);
                }
            }
            assert_eq!(got, model.current());
            format!("create_list({list:?}, {start}, {shuffle:?})")
        }
        2 => {
            let track = rng.random_range(0..70);
            tracklist.play_track(track);
            let at = model.at();
            model.insert(at, &[track]);
            if model.queue_end > at {
                model.queue_end += 1;
            }
            model.head = Some(at);
            model.normalize_queue_end();
            format!("play_track({track})")
        }
        3..=5 => {
            assert_eq!(tracklist.next(), model.next());
            "next".to_owned()
        }
        6 => {
            let expected = model.head.filter(|head| *head > 0).map(|head| {
                model.head = Some(head - 1);
                model.normalize_queue_end();
                model.tape[head - 1]
            });
            assert_eq!(tracklist.previous(), expected);
            "previous".to_owned()
        }
        7 => {
            let position = any_position(rng);
            let expected = (position < len).then(|| {
                model.head = Some(position);
                model.normalize_queue_end();
                model.tape[position]
            });
            assert_eq!(tracklist.jump(position), expected);
            format!("jump({position})")
        }
        8 => {
            let position = any_position(rng);
            let at = model.at();
            let expected = model.is_ahead(position).then(|| {
                let track = model.tape.remove(position);
                model.tape.insert(at, track);
                if position > at && position >= model.queue_end && model.queue_end > at {
                    model.queue_end += 1;
                }
                model.head = Some(at);
                model.normalize_queue_end();
                track
            });
            assert_eq!(tracklist.bring_next(position), expected);
            format!("bring_next({position})")
        }
        9 | 10 => {
            let tracks: Vec<u32> = (0..rng.random_range(0..4))
                .map(|_| rng.random_range(0..70))
                .collect();
            if rng.random_bool(0.5) {
                tracklist.play_next(&tracks);
                if !tracks.is_empty() {
                    let start = model.at();
                    model.insert(start, &tracks);
                    model.queue_end = model.queue_end.max(start) + tracks.len();
                }
                format!("play_next({tracks:?})")
            } else {
                tracklist.add_to_queue(&tracks);
                if !tracks.is_empty() {
                    let start = model.at();
                    let at = model.queue_end.max(start);
                    model.insert(at, &tracks);
                    model.queue_end = at + tracks.len();
                }
                format!("add_to_queue({tracks:?})")
            }
        }
        11 => {
            let (from, to) = (any_position(rng), any_position(rng));
            let queued = rng.random_bool(0.5);
            let ok = model.move_entry(from, to, queued);
            assert_eq!(tracklist.move_entry(from, to, queued), ok);
            format!("move_entry({from}, {to}, {queued})")
        }
        12 => {
            let position = any_position(rng);
            let expected = (position < len && Some(position) != model.head).then(|| {
                let track = model.tape.remove(position);
                model.removed(position);
                track
            });
            assert_eq!(tracklist.remove(position), expected);
            format!("remove({position})")
        }
        13 => {
            tracklist.clear_upcoming();
            if model.at() < model.tape.len() {
                let end = model.at();
                model.tape.truncate(end);
                model.queue_end = 0;
            }
            "clear_upcoming".to_owned()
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
                tracklist.clear_queue();
                let start = model.at();
                if model.queue_end > start {
                    model.tape.drain(start..model.queue_end);
                    model.queue_end = 0;
                }
                "clear_queue".to_owned()
            }
        }
        15 => {
            let candidates = &model.tape;
            let track = if candidates.is_empty() || rng.random_bool(0.1) {
                rng.random_range(0..70)
            } else {
                candidates[rng.random_range(0..candidates.len())]
            };
            if rng.random_bool(0.3) {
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
                tracklist.read(0..tracklist.len()),
                tracklist.head(),
                tracklist.queue_len(),
                tracklist.repeat(),
            );
            steps.push(step(&mut rng, &mut model, &mut tracklist));
            let after = (
                tracklist.read(0..tracklist.len()),
                tracklist.head(),
                tracklist.queue_len(),
                tracklist.repeat(),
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
        let mut ahead = tracklist.clone();
        let played: Vec<u32> = (0..6).map_while(|_| ahead.next()).collect();
        assert_eq!(
            played,
            tracklist.upcoming(6),
            "seed {seed}: upcoming is not what plays"
        );
    }
}
