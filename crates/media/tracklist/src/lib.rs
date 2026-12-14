//! The persisted unified tape, head and queue pointer (ADR 0007).
//!
//! One sequence `L` lives in Turso; only scalar state (`head`, `queue_end`,
//! `len`, `repeat`) and requested pages are resident:
//!
//! - History: `L[0 .. head]`
//! - Current: `L[head]`
//! - Queue:   `L[head + 1 .. queue_end]` (empty when `queue_end == 0`)
//! - Next up: `L[queue_end.max(head + 1) .. len]`
//!
//! Navigation (`next`, `previous`, `jump`) moves only `head` and never changes
//! the order of the tracklist. Random order is applied at creation time via a
//! seeded Feistel permutation.

mod feistel;
mod schema;
mod storage;
use feistel::FeistelPermutation;
use pollster::block_on;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    hash::Hash,
    marker::PhantomData,
    ops::Range,
    path::Path,
    sync::{Arc, Mutex},
};
use storage::{
    INSERT_ROWS, POSITION, STATE, Storage, execute, insert_rows, scalar, shift, shift_range, value,
};
pub use storage::{Result, Source, SourceBuilder};
use turso::{Connection, params};

pub trait Track: Copy + Eq + Hash + Serialize + DeserializeOwned {}
impl<T: Copy + Eq + Hash + Serialize + DeserializeOwned> Track for T {}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Repeat {
    #[default]
    Off,
    All,
    One,
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct State {
    head: Option<usize>,
    len: usize,
    /// First index after the manual queue (`L[after_head .. queue_end]` is Queue).
    /// Always `<= len`, and normalized to `0` whenever `queue_end <= after_head`
    /// so draining or jumping past the queue never resurrects earlier tracks into Queue.
    queue_end: usize,
    repeat: Repeat,
    version: u64,
}

impl State {
    fn after_head(&self) -> usize {
        self.head.map_or(0, |h| h + 1)
    }

    fn normalize_queue_end(&mut self) {
        if self.queue_end <= self.after_head() {
            self.queue_end = 0;
        }
    }
}

pub struct Tracklist<T> {
    storage: Arc<Storage>,
    state: State,
    error: Mutex<Option<String>>,
    marker: PhantomData<T>,
}
impl<T: Track> Default for Tracklist<T> {
    fn default() -> Self {
        Self::new()
    }
}
impl<T: Track> Tracklist<T> {
    /// A disposable database, useful for standalone callers and tests.
    pub fn new() -> Self {
        Self::open_inner(None).expect("create tracklist database")
    }
    /// Reopen the device-local tracklist of a library. Does not start audio.
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        Self::open_inner(Some(path.as_ref()))
    }
    fn open_inner(path: Option<&Path>) -> Result<Self> {
        let storage = Storage::open(path)?;
        let state = {
            let _connection = storage.connection.lock().unwrap();
            storage
                .saved(STATE)?
                .map(|value| serde_json::from_str(&value))
                .transpose()?
                .unwrap_or_default()
        };
        Ok(Self {
            storage,
            state,
            error: Mutex::new(None),
            marker: PhantomData,
        })
    }
    pub fn source(&self) -> SourceBuilder<T> {
        SourceBuilder::new(self.storage.clone())
    }
    /// IDs are shared with source entries, including native repeat copies.
    pub fn fresh_id(&self) -> u64 {
        self.storage.id()
    }
    pub fn take_error(&self) -> Option<String> {
        self.error.lock().unwrap().take()
    }
    pub fn has_error(&self) -> bool {
        self.error.lock().unwrap().is_some()
    }
    fn after_head(&self) -> usize {
        self.state.after_head()
    }
    fn read_db<R: Default>(&self, f: impl FnOnce(&Connection) -> Result<R>) -> R {
        match f(&self.storage.connection.lock().unwrap()) {
            Ok(r) => r,
            Err(e) => {
                *self.error.lock().unwrap() = Some(e.to_string());
                R::default()
            }
        }
    }
    fn edit<R: Default>(&mut self, f: impl FnOnce(&Connection, &mut State) -> Result<R>) -> R {
        self.edit_if(|c, s| Ok((true, f(c, s)?)))
    }
    fn edit_if<R: Default>(
        &mut self,
        f: impl FnOnce(&Connection, &mut State) -> Result<(bool, R)>,
    ) -> R {
        let mut state = self.state.clone();
        let result: Result<(bool, R)> = {
            let c = self.storage.connection.lock().unwrap();
            (|| {
                execute(&c, "BEGIN IMMEDIATE", ())?;
                let (changed, result) = f(&c, &mut state)?;
                if changed {
                    state.version += 1;
                    self.storage.save(STATE, serde_json::to_string(&state)?)?;
                    execute(&c, "COMMIT", ())?;
                } else {
                    execute(&c, "ROLLBACK", ())?;
                }
                Ok((changed, result))
            })()
            .inspect_err(|_| {
                let _ = execute(&c, "ROLLBACK", ());
            })
        };
        match result {
            Ok((changed, r)) => {
                if changed {
                    self.state = state;
                }
                r
            }
            Err(e) => {
                *self.error.lock().unwrap() = Some(e.to_string());
                R::default()
            }
        }
    }

    /// Create a tracklist from a frozen source, replacing everything.
    /// Random order (`seed.is_some()`) starts at permutation zero.
    pub fn create(&mut self, source: Source<T>, start: usize, seed: Option<u64>) -> Option<T> {
        self.create_unless(source, start, seed, || false)
    }
    /// Abort a long creation without replacing the previous committed tracklist.
    pub fn create_unless(
        &mut self,
        source: Source<T>,
        start: usize,
        seed: Option<u64>,
        cancelled: impl Fn() -> bool,
    ) -> Option<T> {
        if start >= source.len || !Arc::ptr_eq(&self.storage, &source.storage) {
            return None;
        }
        let cancel = || -> Result<()> {
            if cancelled() {
                Err("tracklist activation cancelled".into())
            } else {
                Ok(())
            }
        };
        self.edit(|c, s| {
            cancel()?;
            if scalar(
                c,
                "SELECT count(*) FROM records WHERE source=?",
                [source.id as i64],
            )? as usize
                != source.len
            {
                return Err("source is no longer available".into());
            }
            cancel()?;
            execute(c, "DELETE FROM sequence", ())?;
            if let Some(seed) = seed {
                // The record ids in source order, then written in permuted
                // order: no lookup per entry.
                let mut ids = Vec::with_capacity(source.len);
                let mut statement = block_on(
                    c.prepare_cached("SELECT id FROM records WHERE source=? ORDER BY ordinal"),
                )?;
                let mut rows = block_on(statement.query([source.id as i64]))?;
                while let Some(row) = block_on(rows.next())? {
                    if ids.len().is_multiple_of(INSERT_ROWS) {
                        cancel()?;
                    }
                    ids.push(row.get::<i64>(0)?);
                }
                drop(rows);
                let permutation = FeistelPermutation::new(ids.len(), seed);
                for start in (0..ids.len()).step_by(INSERT_ROWS) {
                    cancel()?;
                    let end = (start + INSERT_ROWS).min(ids.len());
                    let chunk: Vec<[turso::Value; 2]> = (start..end)
                        .map(|p| [(p as i64).into(), ids[permutation.permute(p)].into()])
                        .collect();
                    insert_rows(c, "sequence", &chunk)?;
                }
            } else {
                cancel()?;
                execute(
                    c,
                    "INSERT INTO sequence SELECT ordinal,id FROM records WHERE source=?",
                    [source.id as i64],
                )?;
            }
            s.len = source.len;
            s.head = Some(if seed.is_some() { 0 } else { start });
            s.queue_end = 0;
            execute(
                c,
                "DELETE FROM records WHERE source IS NOT ?",
                [source.id as i64],
            )?;
            let first = value(c, s.head.unwrap())?;
            cancel()?;
            Ok(first)
        })
    }
    /// Convenience wrapper around `create` for small in-memory lists.
    pub fn create_list(&mut self, tracks: Vec<T>, start: usize, seed: Option<u64>) -> Option<T> {
        if start >= tracks.len() {
            return None;
        }
        let mut source = self.source();
        for t in tracks {
            if let Err(e) = source.push(t) {
                *self.error.lock().unwrap() = Some(e.to_string());
                return None;
            }
        }
        match source.finish() {
            Ok(source) => self.create(source, start, seed),
            Err(e) => {
                *self.error.lock().unwrap() = Some(e.to_string());
                None
            }
        }
    }
    /// Insert `track` immediately after the head (or at 0 if empty) and move
    /// the head to it: "play next", then "next". Preserves the pending queue.
    pub fn play_track(&mut self, track: T) {
        self.play_record(self.fresh_id(), track)
    }
    /// `play_track` as the record `id`: a fresh id, or the one `track` was
    /// made with (`push_with`), which keeps the record if it still exists.
    pub fn play_record(&mut self, id: u64, track: T) {
        self.edit(|c, s| {
            let at = s.after_head();
            shift(c, at, 1)?;
            execute(
                c,
                "INSERT OR IGNORE INTO records VALUES(?,NULL,NULL,?)",
                params![id as i64, serde_json::to_string(&track)?],
            )?;
            execute(
                c,
                "INSERT INTO sequence VALUES(?,?)",
                params![at as i64, id as i64],
            )?;
            s.len += 1;
            if s.queue_end > at {
                s.queue_end += 1;
            }
            s.head = Some(at);
            s.normalize_queue_end();
            Ok(())
        });
    }
    /// Move an upcoming entry (`position >= after_head`) immediately after the
    /// head and make it current in one transaction. Used only when a native
    /// player advances past a concurrent edit so what the user inserted stays
    /// ahead (ADR 0007, section 3).
    pub fn bring_next(&mut self, position: usize) -> Option<T> {
        let at = self.after_head();
        if position >= self.len() || position < at {
            return None;
        }
        if position == at {
            return self.jump(at);
        }
        self.edit(|c, s| {
            let record = scalar(
                c,
                "SELECT record FROM sequence WHERE pos=?",
                [position as i64],
            )?;
            execute(c, "DELETE FROM sequence WHERE pos=?", [position as i64])?;
            shift_range(c, at, position, 1)?;
            execute(
                c,
                "INSERT INTO sequence VALUES(?,?)",
                params![at as i64, record],
            )?;
            if position >= s.queue_end && s.queue_end > at {
                s.queue_end += 1;
            }
            s.head = Some(at);
            s.normalize_queue_end();
            value(c, at)
        })
    }

    pub fn current(&self) -> Option<T> {
        self.state.head.and_then(|h| self.get(h))
    }
    pub fn head(&self) -> Option<usize> {
        self.state.head
    }
    /// Saves how far into the current entry playback is, in ms, for a
    /// restart to go on from there. Not an edit: the version stays.
    pub fn save_position(&self, ms: u64) {
        let Some(entry) = self.current() else {
            return;
        };
        self.read_db(|_| {
            self.storage
                .save(POSITION, serde_json::to_string(&(entry, ms))?)
        });
    }
    /// How far into the current entry playback was saved, if it was saved
    /// on this entry: on another, it starts from the beginning.
    pub fn saved_position(&self) -> Option<u64> {
        let current = self.current()?;
        let saved: Option<(T, u64)> = self.read_db(|_| {
            Ok(self
                .storage
                .saved(POSITION)?
                .map(|value| serde_json::from_str(&value))
                .transpose()?)
        });
        saved
            .filter(|(entry, _)| *entry == current)
            .map(|(_, ms)| ms)
    }
    pub fn len(&self) -> usize {
        self.state.len
    }
    pub fn history_len(&self) -> usize {
        self.state.head.unwrap_or(0)
    }
    pub fn queue_len(&self) -> usize {
        self.state.queue_end.saturating_sub(self.after_head())
    }
    pub fn upcoming_len(&self) -> usize {
        self.state
            .len
            .saturating_sub(self.state.queue_end.max(self.after_head()))
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    pub fn has_upcoming(&self) -> bool {
        self.after_head() < self.len()
    }
    pub fn get(&self, position: usize) -> Option<T> {
        self.read_db(|c| value(c, position))
    }
    /// Read a bounded slice of the full tape `L[0..len]`.
    pub fn read(&self, range: Range<usize>) -> Vec<T> {
        let start = range.start.min(self.len());
        let end = range.end.min(self.len());
        self.read_db(|c| storage::entries(c, start..end))
    }
    /// Read a bounded slice of History `L[0..head]`.
    pub fn read_history(&self, range: Range<usize>) -> Vec<T> {
        let len = self.history_len();
        let start = range.start.min(len);
        let end = range.end.min(len);
        self.read_db(|c| storage::entries(c, start..end))
    }
    /// Read a bounded slice of Queue `L[after_head..queue_end]` (0-indexed within Queue).
    pub fn read_queue(&self, range: Range<usize>) -> Vec<T> {
        let base = self.after_head();
        let len = self.queue_len();
        let start = base + range.start.min(len);
        let end = base + range.end.min(len);
        self.read_db(|c| storage::entries(c, start..end))
    }
    /// Read a bounded slice of Next up `L[queue_end.max(after_head)..len]` (0-indexed within Next up).
    pub fn read_upcoming(&self, range: Range<usize>) -> Vec<T> {
        let base = self.state.queue_end.max(self.after_head());
        let len = self.upcoming_len();
        let start = base + range.start.min(len);
        let end = base + range.end.min(len);
        self.read_db(|c| storage::entries(c, start..end))
    }
    pub fn recent(&self, n: usize) -> Vec<T> {
        let head = self.history_len();
        let mut entries = self.read(head.saturating_sub(n)..head);
        entries.reverse();
        entries
    }
    pub fn version(&self) -> u64 {
        self.state.version
    }
    pub fn repeat(&self) -> Repeat {
        self.state.repeat
    }
    pub fn upcoming(&self, n: usize) -> Vec<T> {
        let len = self.len();
        if len == 0 || n == 0 {
            return Vec::new();
        }
        let at = self.after_head().min(len);
        let mut result = self.read(at..at.saturating_add(n));
        if self.repeat() == Repeat::All {
            while result.len() < n {
                let more = self.read(0..n - result.len());
                if more.is_empty() {
                    break;
                }
                result.extend(more);
            }
        }
        result
    }

    /// Move `head` to `p` without changing the order of the tracklist.
    pub fn jump(&mut self, p: usize) -> Option<T> {
        if p >= self.len() {
            return None;
        }
        self.edit(|c, s| {
            s.head = Some(p);
            s.normalize_queue_end();
            value(c, p)
        })
    }
    /// Move `head` one step backward without changing the order of the tracklist.
    pub fn previous(&mut self) -> Option<T> {
        let h = self.head()?.checked_sub(1)?;
        self.jump(h)
    }
    /// Move `head` one step forward without changing the order of the tracklist.
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> Option<T> {
        let at = self.after_head();
        if at < self.len() {
            self.jump(at)
        } else if self.repeat() == Repeat::All && self.len() > 0 {
            self.jump(0)
        } else {
            None
        }
    }

    /// Insert a frozen source into the Queue: immediately after `head` when
    /// `next == true` (`PlayNext`), or at `queue_end.max(after_head)` when
    /// `next == false` (`AddToQueue`).
    pub fn queue_source(&mut self, source: Source<T>, next: bool) {
        if source.is_empty() || !Arc::ptr_eq(&self.storage, &source.storage) {
            return;
        }
        self.edit(|c, s| {
            if scalar(
                c,
                "SELECT count(*) FROM records WHERE source=?",
                [source.id as i64],
            )? as usize
                != source.len
            {
                return Err("source is no longer available".into());
            }
            let start = s.after_head();
            let at = if next { start } else { s.queue_end.max(start) };
            shift(c, at, source.len as i64)?;
            execute(
                c,
                "INSERT INTO sequence SELECT ordinal+?,id FROM records WHERE source=?",
                params![at as i64, source.id as i64],
            )?;
            s.len += source.len;
            s.queue_end = s.queue_end.max(start) + source.len;
            Ok(())
        });
    }
    fn queue(&mut self, tracks: &[T], next: bool) {
        let mut source = self.source();
        for t in tracks {
            if let Err(e) = source.push(*t) {
                *self.error.lock().unwrap() = Some(e.to_string());
                return;
            }
        }
        match source.finish() {
            Ok(s) => self.queue_source(s, next),
            Err(e) => *self.error.lock().unwrap() = Some(e.to_string()),
        }
    }
    pub fn play_next(&mut self, tracks: &[T]) {
        self.queue(tracks, true)
    }
    pub fn add_to_queue(&mut self, tracks: &[T]) {
        self.queue(tracks, false)
    }

    /// Move a non-current entry so that it ends at `to`, in the Queue when
    /// `queued`, the other entries closing up behind it and making room
    /// before it. `to` counts in the tape as it is after the move (`< len`).
    ///
    /// Where it lands decides its section: before the current entry, in
    /// History (`queued` must be false); after it, in the Queue when
    /// `queued` (no further than the Queue's end, which may start a Queue),
    /// else in Next up (no earlier than the Queue's end). A move to the same
    /// place with the other `queued` moves it across the Queue / Next up
    /// boundary. Returns false, changing nothing, for any other move.
    pub fn move_entry(&mut self, from: usize, to: usize, queued: bool) -> bool {
        let len = self.len();
        if from >= len || to >= len || Some(from) == self.head() {
            return false;
        }
        let mut target = self.state.clone();
        // Without the entry: what is after it closes up.
        target.head = target.head.map(|head| head - usize::from(from < head));
        let mut queue_end = self.state.queue_end.max(self.after_head());
        queue_end -= usize::from(from < queue_end);
        // With it at `to`: what is from there on makes room.
        match target.head {
            Some(head) if to <= head => {
                if queued {
                    return false;
                }
                target.head = Some(head + 1);
                queue_end += 1;
            }
            _ if queued => {
                if to > queue_end {
                    return false;
                }
                queue_end += 1;
            }
            _ => {
                if to < queue_end {
                    return false;
                }
            }
        }
        target.queue_end = queue_end;
        target.normalize_queue_end();
        if from == to && target.queue_end == self.state.queue_end {
            return true;
        }
        self.edit(|c, s| {
            if from != to {
                let record = scalar(c, "SELECT record FROM sequence WHERE pos=?", [from as i64])?;
                execute(c, "DELETE FROM sequence WHERE pos=?", [from as i64])?;
                if from < to {
                    shift_range(c, from + 1, to + 1, -1)?;
                } else {
                    shift_range(c, to, from, 1)?;
                }
                execute(
                    c,
                    "INSERT INTO sequence VALUES(?,?)",
                    params![to as i64, record],
                )?;
            }
            s.head = target.head;
            s.queue_end = target.queue_end;
            Ok(true)
        })
    }
    /// Remove any non-current entry on the tape (`p < len && Some(p) != head`).
    pub fn remove(&mut self, p: usize) -> Option<T> {
        if p >= self.len() || Some(p) == self.head() {
            return None;
        }
        self.edit(|c, s| {
            let t = value(c, p)?;
            execute(c, "DELETE FROM sequence WHERE pos=?", [p as i64])?;
            shift(c, p + 1, -1)?;
            s.len -= 1;
            if let Some(h) = s.head
                && p < h
            {
                s.head = Some(h - 1);
            }
            if s.queue_end > p {
                s.queue_end -= 1;
            }
            s.normalize_queue_end();
            Ok(t)
        })
    }
    /// Remove all entries currently in Queue (`L[after_head..queue_end]`),
    /// preserving history, current and Next up.
    pub fn clear_queue(&mut self) {
        let start = self.after_head();
        if self.state.queue_end <= start {
            return;
        }
        self.edit(|c, s| {
            let old_end = s.queue_end;
            let count = old_end - start;
            execute(
                c,
                "DELETE FROM sequence WHERE pos>=? AND pos<?",
                params![start as i64, old_end as i64],
            )?;
            shift(c, old_end, -(count as i64))?;
            s.len -= count;
            s.queue_end = 0;
            Ok(())
        });
    }
    /// Remove all upcoming entries (Queue and Next up), preserving history and current.
    pub fn clear_upcoming(&mut self) {
        if !self.has_upcoming() {
            return;
        }
        self.edit(|c, s| {
            let end = s.after_head();
            execute(c, "DELETE FROM sequence WHERE pos>=?", [end as i64])?;
            s.len = end;
            s.queue_end = 0;
            Ok(())
        });
    }
    /// Empty the entire tracklist, keeping `repeat` and `version`.
    pub fn clear(&mut self) {
        self.edit(|c, s| {
            execute(c, "DELETE FROM sequence", ())?;
            execute(c, "DELETE FROM records", ())?;
            // Ids start over: a new entry could take the saved one's.
            execute(c, "DELETE FROM state WHERE id=?", [POSITION])?;
            let repeat = s.repeat;
            let version = s.version;
            *s = State {
                repeat,
                version,
                ..State::default()
            };
            Ok(())
        });
    }

    /// The position of the record `id` (see `push_with` and `play_record`):
    /// the first one after the head, else the first one from the start.
    pub fn find_record(&self, id: u64) -> Option<usize> {
        match self.try_find_record(id) {
            Ok(position) => position,
            Err(e) => {
                *self.error.lock().unwrap() = Some(e.to_string());
                None
            }
        }
    }
    /// Like [`Self::find_record`], distinguishing a database error from an
    /// absent record.
    pub fn try_find_record(&self, id: u64) -> Result<Option<usize>> {
        let c = self.storage.connection.lock().unwrap();
        let at = self.after_head();
        let mut statement = block_on(c.prepare_cached(
            "SELECT pos FROM sequence WHERE record=?
             ORDER BY CASE WHEN pos>=? THEN 0 ELSE 1 END, pos
             LIMIT 1",
        ))?;
        let mut rows = block_on(statement.query(params![id as i64, at as i64]))?;
        block_on(rows.next())?
            .map(|row| Ok(row.get::<i64>(0)? as usize))
            .transpose()
    }
    pub fn forget(&mut self, track: T) {
        self.forget_matching(|t| *t == track)
    }
    pub fn forget_matching(&mut self, matches: impl Fn(&T) -> bool) {
        self.edit_if(|c, s| {
            // One scan, with only one decoded record and the removed positions resident.
            let mut removed = Vec::new();
            let mut statement = block_on(c.prepare_cached(
                "SELECT pos,value FROM sequence JOIN records ON records.id=sequence.record ORDER BY pos",
            ))?;
            let mut rows = block_on(statement.query(()))?;
            while let Some(row) = block_on(rows.next())? {
                if matches(&serde_json::from_str(&row.get::<String>(1)?)?) {
                    removed.push(row.get::<i64>(0)? as usize);
                }
            }
            drop(rows);
            if removed.is_empty() {
                return Ok((false, ()));
            }
            // Compact in one ascending pass: each kept entry moves down by the
            // number removed before it, into a position already freed (one
            // key change per entry, where `shift` makes two).
            let mut gone = 0;
            for p in removed[0]..s.len {
                if removed.get(gone) == Some(&p) {
                    execute(c, "DELETE FROM sequence WHERE pos=?", [p as i64])?;
                    gone += 1;
                } else {
                    execute(
                        c,
                        "UPDATE sequence SET pos=? WHERE pos=?",
                        params![(p - gone) as i64, p as i64],
                    )?;
                }
            }
            let before = |limit: usize| removed.partition_point(|&p| p < limit);
            s.len -= removed.len();
            s.queue_end -= before(s.queue_end);
            s.head = s
                .head
                .and_then(|h| (s.len > 0).then(|| (h - before(h)).min(s.len - 1)));
            s.normalize_queue_end();
            Ok((true, ()))
        })
    }

    pub fn set_repeat(&mut self, repeat: Repeat) {
        if self.repeat() != repeat {
            self.edit(|_, s| {
                s.repeat = repeat;
                Ok(())
            });
        }
    }
}

impl<T: Track> Clone for Tracklist<T> {
    fn clone(&self) -> Self {
        let mut copy = Self::new();
        let from = self.storage.connection.lock().unwrap();
        let to = copy.storage.connection.lock().unwrap();
        execute(&to, "BEGIN", ()).unwrap();
        for (table, columns) in [("records", 4), ("sequence", 2), ("state", 2)] {
            let insert = format!(
                "INSERT OR REPLACE INTO {table} VALUES({})",
                vec!["?"; columns].join(",")
            );
            let mut rows = block_on(from.query(format!("SELECT * FROM {table}"), ())).unwrap();
            while let Some(row) = block_on(rows.next()).unwrap() {
                let values: Vec<turso::Value> =
                    (0..columns).map(|i| row.get_value(i).unwrap()).collect();
                execute(&to, &insert, values).unwrap();
            }
        }
        execute(&to, "COMMIT", ()).unwrap();
        drop(to);
        copy.state = self.state.clone();
        copy.storage.ids.store(
            self.storage.ids.load(std::sync::atomic::Ordering::Relaxed),
            std::sync::atomic::Ordering::Relaxed,
        );
        copy
    }
}
