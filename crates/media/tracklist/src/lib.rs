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
pub use storage::{Result, Source, SourceBuilder};
use storage::{Storage, execute, scalar, shift, shift_range, value};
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
                .saved_state()?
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
                    self.storage.save_state(serde_json::to_string(&state)?)?;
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
            execute(c, "DELETE FROM sequence", ())?;
            let mut insert = block_on(c.prepare(
                "INSERT INTO sequence SELECT ?,id FROM records WHERE source=? AND ordinal=?",
            ))?;
            let permutation = seed.map(|seed| FeistelPermutation::new(source.len, seed));
            for p in 0..source.len {
                if p % 128 == 0 && cancelled() {
                    return Err("tracklist activation cancelled".into());
                }
                let ordinal = permutation.map_or(p, |f| f.permute(p));
                block_on(insert.execute(params![p as i64, source.id as i64, ordinal as i64]))?;
            }
            s.len = source.len;
            s.head = Some(if seed.is_some() { 0 } else { start });
            s.queue_end = 0;
            execute(
                c,
                "DELETE FROM records WHERE source IS NOT ?",
                [source.id as i64],
            )?;
            value(c, s.head.unwrap())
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
        let id = self.fresh_id();
        self.edit(|c, s| {
            let at = s.after_head();
            shift(c, at, 1)?;
            execute(
                c,
                "INSERT INTO records VALUES(?,NULL,NULL,?)",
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
            let record = scalar(c, "SELECT record FROM sequence WHERE pos=?", [position as i64])?;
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
        let mut p = self.after_head();
        let mut result = Vec::with_capacity(n.min(len));
        while result.len() < n {
            if p >= len {
                if self.repeat() != Repeat::All {
                    break;
                }
                p = 0;
            }
            if let Some(t) = self.get(p) {
                result.push(t);
            } else {
                break;
            }
            p += 1;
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

    /// Exchange two non-current entries on the tape. `queue_end` stays put so
    /// swapping across the Queue / Next up boundary moves entries between them.
    pub fn swap(&mut self, a: usize, b: usize) -> bool {
        if a >= self.len() || b >= self.len() || Some(a) == self.head() || Some(b) == self.head() {
            return false;
        }
        self.edit(|c, _| {
            let x = scalar(c, "SELECT record FROM sequence WHERE pos=?", [a as i64])?;
            let y = scalar(c, "SELECT record FROM sequence WHERE pos=?", [b as i64])?;
            execute(
                c,
                "UPDATE sequence SET record=? WHERE pos=?",
                params![y, a as i64],
            )?;
            execute(
                c,
                "UPDATE sequence SET record=? WHERE pos=?",
                params![x, b as i64],
            )?;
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

    pub fn find(&self, track: T) -> Option<usize> {
        self.read_db(|c| {
            let at = self.after_head();
            let mut statement = block_on(c.prepare_cached(
                "SELECT pos FROM sequence JOIN records ON records.id=sequence.record
                 WHERE value=?
                 ORDER BY CASE WHEN pos>=? THEN 0 ELSE 1 END, pos
                 LIMIT 1",
            ))?;
            let mut rows =
                block_on(statement.query(params![serde_json::to_string(&track)?, at as i64]))?;
            block_on(rows.next())?
                .map(|row| Ok(row.get::<i64>(0)? as usize))
                .transpose()
        })
    }
    pub fn forget(&mut self, track: T) {
        self.forget_matching(|t| *t == track)
    }
    pub fn forget_matching(&mut self, matches: impl Fn(&T) -> bool) {
        self.edit_if(|c, s| {
            // Compact in one pass, with only one decoded record resident.
            let mut removed = 0;
            let mut before_head = 0;
            let mut before_queue_end = 0;
            for p in 0..s.len {
                if let Some(t) = value::<T>(c, p)?
                    && matches(&t)
                {
                    execute(c, "DELETE FROM sequence WHERE pos=?", [p as i64])?;
                    removed += 1;
                    if p < s.queue_end {
                        before_queue_end += 1;
                    }
                    if s.head.is_some_and(|h| p < h) {
                        before_head += 1;
                    }
                } else if removed > 0 {
                    execute(
                        c,
                        "UPDATE sequence SET pos=? WHERE pos=?",
                        params![(p - removed) as i64, p as i64],
                    )?;
                }
            }
            if removed == 0 {
                return Ok((false, ()));
            }
            s.len -= removed;
            s.queue_end -= before_queue_end;
            s.head = s
                .head
                .and_then(|h| (s.len > 0).then(|| (h - before_head).min(s.len - 1)));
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
        for (table, columns) in [("records", 4), ("sequence", 2)] {
            let mut rows = block_on(from.query(format!("SELECT * FROM {table}"), ())).unwrap();
            while let Some(row) = block_on(rows.next()).unwrap() {
                if columns == 4 {
                    execute(
                        &to,
                        "INSERT INTO records VALUES(?,?,?,?)",
                        params![
                            row.get::<i64>(0).unwrap(),
                            row.get::<Option<i64>>(1).unwrap(),
                            row.get::<Option<i64>>(2).unwrap(),
                            row.get::<String>(3).unwrap()
                        ],
                    )
                    .unwrap();
                } else {
                    execute(
                        &to,
                        "INSERT INTO sequence VALUES(?,?)",
                        params![row.get::<i64>(0).unwrap(), row.get::<i64>(1).unwrap()],
                    )
                    .unwrap();
                }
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
