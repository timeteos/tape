//! The persisted tape, head and added queue (ADR 0007).
//! Sources and sequence entries live in Turso; only scalar state and requested
//! pages are resident. Random order uses a seeded Feistel permutation.

mod feistel;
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
use storage::{Storage, execute, scalar, shift, value};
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
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Added(usize),
    Tape(usize),
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct State {
    head: Option<usize>,
    len: usize,
    added: usize,
    shuffled: bool,
    repeat: Repeat,
    version: u64,
    seed: Option<u64>,
    list_start: Option<usize>,
    source: Option<u64>,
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
            let c = storage.connection.lock().unwrap();
            let mut rows = block_on(c.query("SELECT value FROM state WHERE id=1", ()))?;
            match block_on(rows.next())? {
                Some(r) => serde_json::from_str(&r.get::<String>(0)?)?,
                None => State::default(),
            }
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
    fn read<R: Default>(&self, f: impl FnOnce(&Connection) -> Result<R>) -> R {
        match f(&self.storage.connection.lock().unwrap()) {
            Ok(r) => r,
            Err(e) => {
                *self.error.lock().unwrap() = Some(e.to_string());
                R::default()
            }
        }
    }
    fn edit<R: Default>(&mut self, f: impl FnOnce(&Connection, &mut State) -> Result<R>) -> R {
        let mut state = self.state.clone();
        let result: Result<R> = {
            let c = self.storage.connection.lock().unwrap();
            (|| {
                execute(&c, "BEGIN IMMEDIATE", ())?;
                let result = f(&c, &mut state)?;
                state.version += 1;
                execute(
                    &c,
                    "INSERT OR REPLACE INTO state VALUES(1,?)",
                    [serde_json::to_string(&state)?],
                )?;
                execute(&c, "COMMIT", ())?;
                Ok(result)
            })()
            .inspect_err(|_| {
                let _ = execute(&c, "ROLLBACK", ());
            })
        };
        match result {
            Ok(r) => {
                self.state = state;
                r
            }
            Err(e) => {
                *self.error.lock().unwrap() = Some(e.to_string());
                R::default()
            }
        }
    }

    /// Replace everything with a frozen source. Random starts at permutation zero.
    pub fn play_source(&mut self, source: Source<T>, start: usize, seed: Option<u64>) -> Option<T> {
        self.play_source_unless(source, start, seed, || false)
    }
    /// Abort a long activation without replacing the previous committed tracklist.
    pub fn play_source_unless(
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
                "INSERT INTO sequence SELECT 0,?,id FROM records WHERE source=? AND ordinal=?",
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
            s.added = 0;
            s.head = Some(if seed.is_some() { 0 } else { start });
            s.shuffled = seed.is_some();
            s.seed = seed;
            s.list_start = Some(0);
            s.source = Some(source.id);
            // Keep only records used by the new tape. Frozen source ordinals stay intact.
            execute(
                c,
                "DELETE FROM records WHERE source IS NOT ?",
                [source.id as i64],
            )?;
            value(c, 0, s.head.unwrap())
        })
    }
    pub fn play_list(&mut self, tracks: Vec<T>, start: usize, shuffle: Option<u64>) -> Option<T> {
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
            Ok(source) => self.play_source(source, start, shuffle),
            Err(e) => {
                *self.error.lock().unwrap() = Some(e.to_string());
                None
            }
        }
    }
    pub fn play_track(&mut self, track: T) {
        let id = self.fresh_id();
        self.edit(|c, s| {
            let at = s.head.map_or(0, |h| h + 1);
            shift(c, 0, at, 1)?;
            execute(
                c,
                "INSERT INTO records VALUES(?,NULL,NULL,?)",
                params![id as i64, serde_json::to_string(&track)?],
            )?;
            execute(
                c,
                "INSERT INTO sequence VALUES(0,?,?)",
                params![at as i64, id as i64],
            )?;
            s.len += 1;
            if let Some(start) = &mut s.list_start
                && *start >= at
            {
                *start += 1;
            }
            s.head = Some(at);
            Ok(())
        });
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
    pub fn is_empty(&self) -> bool {
        self.len() == 0 && self.added_len() == 0
    }
    pub fn has_upcoming(&self) -> bool {
        self.added_len() > 0
            || self
                .state
                .head
                .map_or(!self.is_empty(), |h| h + 1 < self.len())
    }
    pub fn added_len(&self) -> usize {
        self.state.added
    }
    pub fn get(&self, position: usize) -> Option<T> {
        self.read(|c| value(c, 0, position))
    }
    pub fn entries(&self, range: Range<usize>) -> Vec<T> {
        self.read(|c| {
            storage::entries(c, 0, range.start.min(self.len())..range.end.min(self.len()))
        })
    }
    pub fn added_entries(&self, range: Range<usize>) -> Vec<T> {
        self.read(|c| {
            storage::entries(
                c,
                1,
                range.start.min(self.added_len())..range.end.min(self.added_len()),
            )
        })
    }
    pub fn recent(&self, n: usize) -> Vec<T> {
        let head = self.head().unwrap_or(0);
        let mut entries = self.entries(head.saturating_sub(n)..head);
        entries.reverse();
        entries
    }
    pub fn version(&self) -> u64 {
        self.state.version
    }
    pub fn shuffled(&self) -> bool {
        self.state.shuffled
    }
    pub fn repeat(&self) -> Repeat {
        self.state.repeat
    }
    #[doc(hidden)]
    pub fn written_out(&self) -> usize {
        0
    }
    pub fn upcoming(&self, n: usize) -> Vec<T> {
        let at = self.head().map_or(0, |h| h + 1);
        let added = self.added_len();
        let len = self.len() + added;
        let wrap = self
            .state
            .list_start
            .map_or(0, |start| if start >= at { start + added } else { start });
        let mut p = at;
        let mut result = Vec::with_capacity(n.min(len));
        while result.len() < n {
            if p >= len {
                if self.repeat() != Repeat::All || len == 0 {
                    break;
                }
                if wrap >= len {
                    break;
                }
                p = wrap;
            }
            let track = if p < at {
                self.get(p)
            } else if p < at + added {
                self.read(|c| value(c, 1, p - at))
            } else {
                self.get(p - added)
            };
            if let Some(t) = track {
                result.push(t);
            } else {
                break;
            }
            p += 1;
        }
        result
    }
    pub fn jump(&mut self, p: usize) -> Option<T> {
        if p >= self.len() {
            return None;
        }
        self.edit(|c, s| {
            s.head = Some(p);
            value(c, 0, p)
        })
    }
    pub fn previous(&mut self) -> Option<T> {
        let h = self.head()?.checked_sub(1)?;
        self.jump(h)
    }
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> Option<T> {
        if self.added_len() > 0 {
            return self.jump_added(0);
        }
        let at = self.head().map_or(0, |h| h + 1);
        if at < self.len() {
            self.jump(at)
        } else if self.repeat() == Repeat::All {
            self.jump(self.state.list_start.unwrap_or(0))
        } else {
            None
        }
    }
    pub fn jump_added(&mut self, index: usize) -> Option<T> {
        if index >= self.added_len() {
            return None;
        }
        self.edit(|c, s| {
            let at = s.head.map_or(0, |h| h + 1);
            let count = index + 1;
            shift(c, 0, at, count as i64)?;
            execute(
                c,
                "UPDATE sequence SET lane=0,pos=pos+? WHERE lane=1 AND pos<?",
                params![at as i64, count as i64],
            )?;
            shift(c, 1, count, -(count as i64))?;
            if let Some(start) = &mut s.list_start
                && *start >= at
            {
                *start += count;
            }
            s.len += count;
            s.added -= count;
            s.head = Some(at + index);
            value(c, 0, at + index)
        })
    }
    pub fn queue_source(&mut self, source: Source<T>, next: bool) {
        if source.is_empty() || !Arc::ptr_eq(&self.storage, &source.storage) {
            return;
        }
        self.edit(|c, s| {
            let at = if next { 0 } else { s.added };
            shift(c, 1, at, source.len as i64)?;
            execute(
                c,
                "INSERT INTO sequence SELECT 1,ordinal+?,id FROM records WHERE source=?",
                params![at as i64, source.id as i64],
            )?;
            s.added += source.len;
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
    fn place(&self, p: Place) -> Option<(i64, usize)> {
        match p {
            Place::Tape(p) if p < self.len() && Some(p) != self.head() => Some((0, p)),
            Place::Added(p) if p < self.added_len() => Some((1, p)),
            _ => None,
        }
    }
    pub fn swap_places(&mut self, a: Place, b: Place) -> bool {
        let (Some((al, a)), Some((bl, b))) = (self.place(a), self.place(b)) else {
            return false;
        };
        self.edit(|c, _| {
            let x = scalar(
                c,
                "SELECT record FROM sequence WHERE lane=? AND pos=?",
                params![al, a as i64],
            )?;
            let y = scalar(
                c,
                "SELECT record FROM sequence WHERE lane=? AND pos=?",
                params![bl, b as i64],
            )?;
            execute(
                c,
                "UPDATE sequence SET record=? WHERE lane=? AND pos=?",
                params![y, al, a as i64],
            )?;
            execute(
                c,
                "UPDATE sequence SET record=? WHERE lane=? AND pos=?",
                params![x, bl, b as i64],
            )?;
            Ok(true)
        })
    }
    pub fn swap(&mut self, a: usize, b: usize) -> bool {
        self.swap_places(Place::Tape(a), Place::Tape(b))
    }
    pub fn swap_added(&mut self, a: usize, b: usize) -> bool {
        self.swap_places(Place::Added(a), Place::Added(b))
    }
    pub fn remove(&mut self, p: usize) -> Option<T> {
        if p >= self.len() || p < self.head().map_or(0, |h| h + 1) {
            return None;
        }
        self.remove_at(0, p)
    }
    pub fn remove_added(&mut self, p: usize) -> Option<T> {
        if p >= self.added_len() {
            return None;
        }
        self.remove_at(1, p)
    }
    fn remove_at(&mut self, lane: i64, p: usize) -> Option<T> {
        self.edit(|c, s| {
            let t = value(c, lane, p)?;
            execute(
                c,
                "DELETE FROM sequence WHERE lane=? AND pos=?",
                params![lane, p as i64],
            )?;
            shift(c, lane, p + 1, -1)?;
            if lane == 0 {
                s.len -= 1;
                if let Some(start) = &mut s.list_start
                    && *start > p
                {
                    *start -= 1;
                }
            } else {
                s.added -= 1;
            }
            Ok(t)
        })
    }
    pub fn clear_added(&mut self) {
        if self.added_len() > 0 {
            self.edit(|c, s| {
                execute(c, "DELETE FROM sequence WHERE lane=1", ())?;
                s.added = 0;
                Ok(())
            });
        }
    }
    /// Remove pending tape and added entries, preserving history and current.
    pub fn clear_upcoming(&mut self) {
        if !self.has_upcoming() {
            return;
        }
        self.edit(|c, s| {
            let end = s.head.map_or(0, |head| head + 1);
            execute(
                c,
                "DELETE FROM sequence WHERE lane=1 OR (lane=0 AND pos>=?)",
                [end as i64],
            )?;
            s.len = end;
            s.added = 0;
            s.list_start = s.list_start.filter(|start| *start < end);
            Ok(())
        });
    }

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
    pub fn find(&self, track: T) -> Option<Place> {
        self.read(|c| {
            let at=self.head().map_or(0,|head|head+1);
            let mut statement=block_on(c.prepare_cached("SELECT lane,pos FROM sequence JOIN records ON records.id=sequence.record WHERE value=? ORDER BY lane DESC, CASE WHEN lane=1 OR pos>=? THEN 0 ELSE 1 END,pos LIMIT 1"))?;
            let mut rows=block_on(statement.query(params![serde_json::to_string(&track)?,at as i64]))?;
            block_on(rows.next())?.map(|row|{
                let position=row.get::<i64>(1)? as usize;
                Ok(if row.get::<i64>(0)?==1{Place::Added(position)}else{Place::Tape(position)})
            }).transpose()
        })
    }
    pub fn forget(&mut self, track: T) {
        self.forget_matching(|t| *t == track)
    }
    pub fn forget_matching(&mut self, matches: impl Fn(&T) -> bool) {
        self.edit(|c, s| {
            // Compact each lane in one pass, with only one decoded record resident.
            for lane in 0..=1 {
                let len = if lane == 0 { s.len } else { s.added };
                let mut removed = 0;
                let mut before = 0;
                let mut before_start = 0;
                for p in 0..len {
                    if let Some(t) = value::<T>(c, lane, p)?
                        && matches(&t)
                    {
                        execute(
                            c,
                            "DELETE FROM sequence WHERE lane=? AND pos=?",
                            params![lane, p as i64],
                        )?;
                        removed += 1;
                        if lane == 0 && s.list_start.is_some_and(|start| p < start) {
                            before_start += 1;
                        }
                        if lane == 0 && s.head.is_some_and(|h| p < h) {
                            before += 1;
                        }
                    } else if removed > 0 {
                        execute(
                            c,
                            "UPDATE sequence SET pos=? WHERE lane=? AND pos=?",
                            params![(p - removed) as i64, lane, p as i64],
                        )?;
                    }
                }
                if lane == 0 {
                    s.len -= removed;
                    s.list_start = s.list_start.and_then(|start| {
                        (start - before_start < s.len).then_some(start - before_start)
                    });
                    s.head = s
                        .head
                        .and_then(|h| (s.len > 0).then(|| (h - before).min(s.len - 1)));
                } else {
                    s.added -= removed;
                }
            }
            Ok(())
        })
    }
    pub fn set_shuffle(&mut self, seed: Option<u64>) {
        let at = self.head().map_or(0, |h| h + 1);
        let count = self.len() - at.min(self.len());
        self.edit(|c, s| {
            execute(c, "CREATE TEMP TABLE IF NOT EXISTS reorder(pos INTEGER PRIMARY KEY,record INTEGER)", ())?;
            execute(c, "DELETE FROM reorder", ())?;
            if let Some(seed) = seed {
                let permutation = FeistelPermutation::new(count, seed);
                let mut insert = block_on(c.prepare(
                    "INSERT INTO reorder SELECT ?,record FROM sequence WHERE lane=0 AND pos=?",
                ))?;
                for position in 0..count {
                    block_on(insert.execute(params![
                        (at + position) as i64,
                        (at + permutation.permute(position)) as i64,
                    ]))?;
                }
            } else {
                // Equal generic values take their original canonical places in turn.
                // Occurrence values include their identity and are therefore distinct.
                execute(c, "WITH base AS (
                    SELECT value,ordinal,row_number() OVER(PARTITION BY value ORDER BY ordinal) AS copy
                    FROM records WHERE source=?
                ), ahead AS (
                    SELECT sequence.pos,record,value,
                        row_number() OVER(PARTITION BY value ORDER BY sequence.pos) AS copy
                    FROM sequence JOIN records ON records.id=sequence.record WHERE lane=0 AND pos>=?
                ) INSERT INTO reorder
                SELECT row_number() OVER(ORDER BY base.ordinal,ahead.pos)-1+?,ahead.record
                FROM ahead LEFT JOIN base ON base.value=ahead.value AND base.copy=ahead.copy",
                    params![s.source.map(|id| id as i64), at as i64, at as i64],
                )?;
            }
            execute(c, "DELETE FROM sequence WHERE lane=0 AND pos>=?", [at as i64])?;
            execute(c, "INSERT INTO sequence SELECT 0,pos,record FROM reorder", ())?;
            execute(c, "DELETE FROM reorder", ())?;
            s.shuffled = seed.is_some();
            s.seed = seed;
            Ok(())
        });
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
        for (table, columns) in [("records", 4), ("sequence", 3)] {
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
                        "INSERT INTO sequence VALUES(?,?,?)",
                        params![
                            row.get::<i64>(0).unwrap(),
                            row.get::<i64>(1).unwrap(),
                            row.get::<i64>(2).unwrap()
                        ],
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
