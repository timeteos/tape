//! The tracklist (ADR 0007): what plays, what played, what comes next.
//!
//! A **tape** of tracks and a **head** on it, like a Turing machine's: the
//! track under the head plays; left of it, the history; right of it, the
//! tracks to come, from the list the user started (an album, a tag, the
//! library), in its order or shuffled. Next to the tape, the tracks the
//! user **added** ("play next", "add to queue"): they play before the rest
//! of the tape, and take their place on it when they do.
//!
//! The tape is cheap however long the list: only what was played or
//! touched is written out; the rest of the list is computed position by
//! position (a shuffle is a permutation of indices, never a shuffled copy).
//!
//! Pure logic: no files, no time, no randomness of its own (a shuffle's
//! seed is given). Tracks are small ids; which tracks may enter (only those
//! whose file is on the device) is the caller's business.

mod feistel;
mod rest;

use std::collections::{HashMap, VecDeque};
use std::hash::Hash;
use std::ops::Range;
use std::sync::Arc;

use rest::Rest;

/// A track: a small id.
pub trait Track: Copy + Eq + Hash {}

impl<T: Copy + Eq + Hash> Track for T {}

/// What happens at the end of the tape.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Repeat {
    /// The tracklist ends.
    #[default]
    Off,
    /// The head goes back to where the last list started, and the same
    /// order plays again.
    All,
    /// One track again and again. That is the player's to do, when the
    /// track ends: [`Tracklist::next`] still moves on (the "next" button).
    One,
}

/// Where a track is: see [`Tracklist::find`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    /// The `index`-th of the tracks added by the user.
    Added(usize),
    /// A position of the tape.
    Tape(usize),
}

/// The tape, its head, and the tracks added by the user.
#[derive(Debug, Clone)]
pub struct Tracklist<T> {
    /// The tape, written out: the history, the current track, and the
    /// tracks ahead that were touched (or computed already).
    cells: Vec<T>,
    /// The rest of the list, after `cells`, computed as needed.
    rest: Option<Rest<T>>,
    /// The position of the current track. `None` only when the tape is
    /// empty.
    head: Option<usize>,
    /// The tracks added by the user, in the order they will play.
    added: Vec<T>,
    /// The last list started.
    list: Option<List<T>>,
    shuffled: bool,
    repeat: Repeat,
    version: u64,
}

/// The last list started: where it starts on the tape (where `Repeat::All`
/// goes back to), and its tracks in their order (to unshuffle).
#[derive(Debug, Clone)]
struct List<T> {
    start: usize,
    tracks: Arc<[T]>,
}

impl<T: Track> Default for Tracklist<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T: Track> Tracklist<T> {
    pub fn new() -> Self {
        Self {
            cells: Vec::new(),
            rest: None,
            head: None,
            added: Vec::new(),
            list: None,
            shuffled: false,
            repeat: Repeat::Off,
            version: 0,
        }
    }

    // ---- Starting ---------------------------------------------------------

    /// `tracks` becomes the list, and `tracks[start]` plays now, after the
    /// current track (which stays in the history). What was ahead on the
    /// tape goes; the tracks added by the user stay, to play next.
    ///
    /// In order, the tracks before `start` go on the tape behind the head,
    /// as if played: "previous" goes back through the list. Shuffled
    /// (`shuffle` is the seed), `tracks[start]` plays first and the others
    /// follow in an order the seed decides.
    ///
    /// Returns the track now playing; `None` (and nothing changes) if
    /// `start` is not in `tracks`.
    pub fn play_list(&mut self, tracks: Vec<T>, start: usize, shuffle: Option<u64>) -> Option<T> {
        if start >= tracks.len() {
            return None;
        }
        let tracks: Arc<[T]> = tracks.into();
        let at = self.next_position();
        self.cells.truncate(at);
        self.rest = None;
        match shuffle {
            None => {
                self.cells.extend_from_slice(&tracks[..=start]);
                self.head = Some(at + start);
                self.rest = Rest::in_order(Arc::clone(&tracks), start + 1);
            }
            Some(seed) => {
                self.cells.push(tracks[start]);
                self.head = Some(at);
                self.rest = Rest::shuffled_without(Arc::clone(&tracks), start, seed);
            }
        }
        self.list = Some(List { start: at, tracks });
        self.shuffled = shuffle.is_some();
        self.changed();
        self.current()
    }

    /// Plays `track` now: written just after the head, which moves onto
    /// it. The rest of the tape stays.
    pub fn play_track(&mut self, track: T) {
        let at = self.next_position();
        self.insert_cells(at, &[track]);
        self.head = Some(at);
        self.changed();
    }

    // ---- The head ---------------------------------------------------------

    /// The track playing.
    pub fn current(&self) -> Option<T> {
        self.head.map(|head| self.cells[head])
    }

    /// The position of the track playing.
    pub fn head(&self) -> Option<usize> {
        self.head
    }

    /// Moves on: to the first track added by the user if any (written on
    /// the tape just after the head), else to the next position of the
    /// tape, else (with [`Repeat::All`]) back to where the list started.
    /// Returns the track now playing, or `None` at the end (the head stays).
    // Not an iterator: it moves the head, which stays at the end.
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> Option<T> {
        let at = self.next_position();
        if !self.added.is_empty() {
            let track = self.added.remove(0);
            self.insert_cells(at, &[track]);
            self.head = Some(at);
        } else if at < self.len() {
            self.write_out(at);
            self.head = Some(at);
        } else {
            let wrap = self.wrap_position()?;
            self.write_out(wrap);
            self.head = Some(wrap);
        }
        self.changed();
        self.current()
    }

    /// Moves back one position. `None` (the head stays) at the start of the
    /// tape.
    pub fn previous(&mut self) -> Option<T> {
        let head = self.head.filter(|head| *head > 0)?;
        self.head = Some(head - 1);
        self.changed();
        self.current()
    }

    /// Moves the head to `position` of the tape. Whatever it passes stays
    /// on the tape: behind the head, it is history.
    pub fn jump(&mut self, position: usize) -> Option<T> {
        if position >= self.len() {
            return None;
        }
        self.write_out(position);
        self.head = Some(position);
        self.changed();
        self.current()
    }

    /// Plays the `index`-th track added by the user now. It and those added
    /// before it are written on the tape just after the head, as if they
    /// had played; the head moves onto it.
    pub fn jump_added(&mut self, index: usize) -> Option<T> {
        if index >= self.added.len() {
            return None;
        }
        let played: Vec<T> = self.added.drain(..=index).collect();
        let at = self.next_position();
        self.insert_cells(at, &played);
        self.head = Some(at + index);
        self.changed();
        self.current()
    }

    // ---- Reading ----------------------------------------------------------

    /// The length of the tape (history, current track, tracks ahead);
    /// the tracks added by the user are not on it yet.
    pub fn len(&self) -> usize {
        self.cells.len() + self.rest.as_ref().map_or(0, Rest::remaining)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0 && self.added.is_empty()
    }

    /// The track at `position` of the tape.
    pub fn get(&self, position: usize) -> Option<T> {
        if position < self.cells.len() {
            return Some(self.cells[position]);
        }
        self.rest.as_ref()?.get(position - self.cells.len())
    }

    /// The tracks at `range` of the tape (fewer at its end).
    pub fn entries(&self, range: Range<usize>) -> Vec<T> {
        let end = range.end.min(self.len());
        (range.start.min(end)..end)
            .map(|position| self.get(position).expect("in the tape"))
            .collect()
    }

    /// The tracks added by the user, in the order they will play.
    pub fn added(&self) -> &[T] {
        &self.added
    }

    /// Exactly what `n` calls to [`Tracklist::next`] would return: the
    /// tracks added, then the tape ahead, then (with [`Repeat::All`]) the
    /// list again. What the player is given to prepare.
    pub fn upcoming(&self, n: usize) -> Vec<T> {
        // The tape as it will be once the added tracks are on it.
        let at = self.next_position();
        let virtual_len = self.len() + self.added.len();
        let virtual_get = |position: usize| -> T {
            if position < at {
                self.get(position).expect("in the tape")
            } else if position < at + self.added.len() {
                self.added[position - at]
            } else {
                self.get(position - self.added.len()).expect("in the tape")
            }
        };
        // Where `Repeat::All` goes back to, on that tape (checked against
        // its length below: the added tracks may be all there is).
        // Without a list, the start of the tape, which nothing shifts.
        let wrap = (self.repeat == Repeat::All).then(|| match &self.list {
            Some(list) if list.start >= at => list.start + self.added.len(),
            Some(list) => list.start,
            None => 0,
        });
        let mut tracks = Vec::with_capacity(n.min(virtual_len));
        let mut position = at;
        while tracks.len() < n {
            if position >= virtual_len {
                match wrap {
                    Some(wrap) if wrap < virtual_len => position = wrap,
                    _ => break,
                }
            }
            tracks.push(virtual_get(position));
            position += 1;
        }
        tracks
    }

    /// Where `track` is: among the added tracks, or at a position of the
    /// tape (searched from just after the head to the end, then from the
    /// start to the head). The first found. Searching the rest of a list
    /// computes it position by position: cheap near the head, as long as
    /// the list far from it.
    pub fn find(&self, track: T) -> Option<Place> {
        if let Some(index) = self.added.iter().position(|added| *added == track) {
            return Some(Place::Added(index));
        }
        let at = self.next_position();
        let len = self.len();
        (at..len)
            .chain(0..at.min(len))
            .find(|position| self.get(*position) == Some(track))
            .map(Place::Tape)
    }

    /// The `n` tracks just behind the head, the nearest first.
    pub fn recent(&self, n: usize) -> Vec<T> {
        let Some(head) = self.head else {
            return Vec::new();
        };
        self.cells[head.saturating_sub(n)..head]
            .iter()
            .rev()
            .copied()
            .collect()
    }

    /// Changes with every change of the tracklist (the head moving
    /// included): what shows it knows when to read it again.
    pub fn version(&self) -> u64 {
        self.version
    }

    /// How many positions of the tape are written out (tests: the rest of
    /// a list stays computed).
    #[doc(hidden)]
    pub fn written_out(&self) -> usize {
        self.cells.len()
    }

    pub fn shuffled(&self) -> bool {
        self.shuffled
    }

    pub fn repeat(&self) -> Repeat {
        self.repeat
    }

    // ---- Changing what comes next -----------------------------------------

    /// Added, to play just after the current track, in this order.
    pub fn play_next(&mut self, tracks: &[T]) {
        if tracks.is_empty() {
            return;
        }
        self.added.splice(0..0, tracks.iter().copied());
        self.changed();
    }

    /// Added, to play after those already added.
    pub fn add_to_queue(&mut self, tracks: &[T]) {
        if tracks.is_empty() {
            return;
        }
        self.added.extend_from_slice(tracks);
        self.changed();
    }

    /// Swaps two positions of the tape ahead of the head. `false` (nothing
    /// changes) if either is not ahead of the head.
    pub fn swap(&mut self, a: usize, b: usize) -> bool {
        if !self.is_ahead(a) || !self.is_ahead(b) {
            return false;
        }
        self.write_out(a.max(b));
        self.cells.swap(a, b);
        self.changed();
        true
    }

    /// Removes a position of the tape ahead of the head.
    pub fn remove(&mut self, position: usize) -> Option<T> {
        if !self.is_ahead(position) {
            return None;
        }
        self.write_out(position);
        let track = self.cells.remove(position);
        self.removed_cell(position);
        self.changed();
        Some(track)
    }

    /// Swaps two of the tracks added by the user.
    pub fn swap_added(&mut self, a: usize, b: usize) -> bool {
        if a >= self.added.len() || b >= self.added.len() {
            return false;
        }
        self.added.swap(a, b);
        self.changed();
        true
    }

    /// Removes one of the tracks added by the user.
    pub fn remove_added(&mut self, index: usize) -> Option<T> {
        if index >= self.added.len() {
            return None;
        }
        let track = self.added.remove(index);
        self.changed();
        Some(track)
    }

    /// Removes the tracks added by the user that have not played.
    pub fn clear_added(&mut self) {
        if !self.added.is_empty() {
            self.added.clear();
            self.changed();
        }
    }

    /// Empties everything: tape, head, added tracks. The repeat mode stays.
    pub fn clear(&mut self) {
        self.cells.clear();
        self.rest = None;
        self.head = None;
        self.added.clear();
        self.list = None;
        self.shuffled = false;
        self.changed();
    }

    /// Removes `track` from everywhere, history included: it was deleted,
    /// or its file is gone. If it was playing, the head moves to the
    /// position after (or, at the end, before).
    pub fn forget(&mut self, track: T) {
        self.forget_matching(|candidate| *candidate == track);
    }

    /// [`Tracklist::forget`] for every track `matches` accepts (all the
    /// occurrences of one track, when tracks carry an occurrence id).
    pub fn forget_matching(&mut self, matches: impl Fn(&T) -> bool) {
        self.added.retain(|added| !matches(added));
        if self
            .rest
            .as_ref()
            .is_some_and(|rest| rest.iter().any(|t| matches(&t)))
        {
            self.write_out_all();
        }
        // In one pass: the head and the start of the list move back by the
        // cells removed before them (the head stays on the next cell if its
        // own is removed; so does the start of the list).
        let before = |end: usize, cells: &[T]| {
            cells[..end.min(cells.len())]
                .iter()
                .filter(|cell| matches(cell))
                .count()
        };
        if let Some(head) = self.head {
            self.head = Some(head - before(head, &self.cells));
        }
        if let Some(list) = &mut self.list {
            list.start -= before(list.start, &self.cells);
        }
        self.cells.retain(|cell| !matches(cell));
        let len = self.len();
        if len == 0 {
            self.head = None;
            self.rest = None;
            self.list = None;
        } else if let Some(head) = self.head
            && head >= len
        {
            self.head = Some(len - 1);
        }
        if let Some(head) = self.head {
            self.write_out(head);
        }
        if let Some(list) = &self.list
            && list.start >= len
        {
            self.list = None;
        }
        self.changed();
    }

    // ---- Modes ------------------------------------------------------------

    /// `Some(seed)`: the tape ahead of the head is shuffled with `seed`.
    /// `None`: it takes back the order of the list. The current track, the
    /// history and the tracks added by the user do not move.
    pub fn set_shuffle(&mut self, seed: Option<u64>) {
        let at = self.next_position();
        let mut ahead = self.cells.split_off(at);
        if let Some(rest) = self.rest.take() {
            ahead.extend(rest.iter());
        }
        match seed {
            Some(seed) => {
                self.rest = Rest::shuffled(ahead.into(), seed);
            }
            None => {
                // Where each track is in the list; a track the list holds
                // twice takes its places in turn.
                let mut places: HashMap<T, VecDeque<usize>> = HashMap::new();
                if let Some(list) = &self.list {
                    for (index, track) in list.tracks.iter().enumerate() {
                        places.entry(*track).or_default().push_back(index);
                    }
                }
                let mut keyed: Vec<(Option<usize>, T)> = ahead
                    .into_iter()
                    .map(|track| {
                        let place = places.get_mut(&track).and_then(VecDeque::pop_front);
                        (place, track)
                    })
                    .collect();
                // Tracks that are not of the list (none, in practice) keep
                // their order, first.
                keyed.sort_by_key(|(place, _)| *place);
                let ahead: Vec<T> = keyed.into_iter().map(|(_, track)| track).collect();
                self.rest = Rest::in_order(ahead.into(), 0);
            }
        }
        self.shuffled = seed.is_some();
        self.changed();
    }

    pub fn set_repeat(&mut self, repeat: Repeat) {
        if self.repeat != repeat {
            self.repeat = repeat;
            self.changed();
        }
    }

    // ---- Inside -----------------------------------------------------------

    /// The position just after the head (0 on an empty tape).
    fn next_position(&self) -> usize {
        self.head.map_or(0, |head| head + 1)
    }

    fn is_ahead(&self, position: usize) -> bool {
        position >= self.next_position() && position < self.len()
    }

    /// Where [`Repeat::All`] sends the head after the end.
    fn wrap_position(&self) -> Option<usize> {
        if self.repeat != Repeat::All {
            return None;
        }
        Some(self.list.as_ref().map_or(0, |list| list.start)).filter(|wrap| *wrap < self.len())
    }

    /// Writes the tape out up to `position` included.
    fn write_out(&mut self, position: usize) {
        while self.cells.len() <= position {
            let Some(track) = self.rest.as_mut().and_then(Rest::take) else {
                break;
            };
            self.cells.push(track);
        }
        if self.rest.as_ref().is_some_and(|rest| rest.remaining() == 0) {
            self.rest = None;
        }
    }

    fn write_out_all(&mut self) {
        if let Some(rest) = self.rest.take() {
            self.cells.extend(rest.iter());
        }
    }

    /// Inserts cells at `at`, the position just after the head (always
    /// written out: the head is).
    fn insert_cells(&mut self, at: usize, tracks: &[T]) {
        debug_assert!(at <= self.cells.len());
        self.cells.splice(at..at, tracks.iter().copied());
        // The list's first track moves with what is inserted before it.
        if let Some(list) = &mut self.list
            && list.start >= at
        {
            list.start += tracks.len();
        }
    }

    /// Keeps the start of the list on its first track when the cell at
    /// `at` is removed (if that was its first track, the next one is).
    fn removed_cell(&mut self, at: usize) {
        if let Some(list) = &mut self.list
            && list.start > at
        {
            list.start -= 1;
        }
    }

    fn changed(&mut self) {
        self.version += 1;
    }
}
