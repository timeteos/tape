//! Device-local Turso storage. All callers serialize access to a connection;
//! source builders flush bounded batches and never hold a transaction across awaits.

use crate::{
    Track,
    schema::{self, Record, SavedState, Sequence},
};
use pollster::block_on;
use std::{
    marker::PhantomData,
    path::Path,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicU64, Ordering},
    },
};
use turso::{Connection, IntoParams, params};

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

pub(crate) struct Storage {
    pub connection: Mutex<Arc<Connection>>,
    db: toasty::Db,
    pub ids: AtomicU64,
    _directory: Option<tempfile::TempDir>,
}

impl Storage {
    pub fn open(path: Option<&Path>) -> Result<Arc<Self>> {
        let directory = path.is_none().then(tempfile::tempdir).transpose()?;
        let path = path
            .map(Path::to_path_buf)
            .unwrap_or_else(|| directory.as_ref().unwrap().path().join("tracklist.db"));
        let database = block_on(turso::Builder::new_local(&path.to_string_lossy()).build())?;
        let connection = Arc::new(database.connect()?);
        let db = {
            // The tracklist API is synchronous, including on native audio threads.
            // Toasty's connection worker must run independently of the caller.
            static RUNTIME: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
            let runtime = RUNTIME.get_or_init(|| {
                tokio::runtime::Builder::new_multi_thread()
                    .worker_threads(1)
                    .enable_time()
                    .build()
                    .expect("start tracklist database worker")
            });
            let _runtime = runtime.enter();
            block_on(tape_db::attach(
                connection.clone(),
                toasty::models!(Record, Sequence, SavedState),
            ))?
        };
        block_on(tape_db::initialize(&connection, &db, schema::VERSION))?;
        block_on(connection.execute_batch("PRAGMA cache_size = -2048; PRAGMA temp_store = FILE;"))?;
        if directory.is_some() {
            execute(&connection, "PRAGMA synchronous = OFF", ())?;
        }
        let next = scalar(&connection, "SELECT coalesce(max(id),0)+1 FROM records", ())? as u64;
        Ok(Arc::new(Self {
            connection: Mutex::new(connection),
            db,
            ids: AtomicU64::new(next),
            _directory: directory,
        }))
    }
    /// Call under the native connection lock, including during edits.
    pub fn saved_state(&self) -> Result<Option<String>> {
        Ok(block_on(
            SavedState::filter_by_id(1)
                .first()
                .exec(&mut self.db.clone()),
        )?
        .map(|row| row.value))
    }

    pub fn save_state(&self, value: String) -> Result<()> {
        block_on(
            SavedState::upsert_by_id(1)
                .value(value)
                .exec(&mut self.db.clone()),
        )?;
        Ok(())
    }

    pub fn id(&self) -> u64 {
        self.ids.fetch_add(1, Ordering::Relaxed)
    }
}

pub(crate) fn execute(c: &Connection, sql: &str, args: impl IntoParams) -> Result<()> {
    let mut statement = block_on(c.prepare_cached(sql))?;
    block_on(statement.execute(args))?;
    Ok(())
}
pub(crate) fn scalar(c: &Connection, sql: &str, args: impl IntoParams) -> Result<i64> {
    let mut statement = block_on(c.prepare_cached(sql))?;
    let mut rows = block_on(statement.query(args))?;
    Ok(block_on(rows.next())?.ok_or("missing scalar")?.get(0)?)
}
pub(crate) fn value<T: Track>(c: &Connection, pos: usize) -> Result<Option<T>> {
    let mut statement = block_on(c.prepare_cached(
        "SELECT value FROM sequence JOIN records ON records.id=sequence.record WHERE pos=?",
    ))?;
    let mut rows = block_on(statement.query([pos as i64]))?;
    block_on(rows.next())?
        .map(|r| Ok(serde_json::from_str(&r.get::<String>(0)?)?))
        .transpose()
}
pub(crate) fn entries<T: Track>(c: &Connection, range: std::ops::Range<usize>) -> Result<Vec<T>> {
    if range.start >= range.end {
        return Ok(Vec::new());
    }
    let mut statement = block_on(c.prepare_cached(
        "SELECT value FROM sequence JOIN records ON records.id=sequence.record WHERE pos>=? AND pos<? ORDER BY pos",
    ))?;
    let mut rows = block_on(statement.query(params![range.start as i64, range.end as i64]))?;
    let mut entries = Vec::new();
    while let Some(row) = block_on(rows.next())? {
        entries.push(serde_json::from_str(&row.get::<String>(0)?)?);
    }
    Ok(entries)
}

/// Shift positions `pos >= from` by `by` through temporary negative positions to
/// avoid primary-key collisions.
pub(crate) fn shift(c: &Connection, from: usize, by: i64) -> Result<()> {
    execute(c, "UPDATE sequence SET pos=-pos-1 WHERE pos>=?", [from as i64])?;
    execute(c, "UPDATE sequence SET pos=-pos-1+? WHERE pos<0", [by])
}

/// Shift positions in `from..to` by `by` through temporary negative positions.
pub(crate) fn shift_range(c: &Connection, from: usize, to: usize, by: i64) -> Result<()> {
    execute(
        c,
        "UPDATE sequence SET pos=-pos-1 WHERE pos>=? AND pos<?",
        params![from as i64, to as i64],
    )?;
    execute(c, "UPDATE sequence SET pos=-pos-1+? WHERE pos<0", [by])
}

/// A frozen disk-backed source, prepared before changing the active sequence.
pub struct Source<T> {
    pub(crate) storage: Arc<Storage>,
    pub(crate) id: u64,
    pub(crate) len: usize,
    marker: PhantomData<T>,
}
impl<T> Source<T> {
    pub fn len(&self) -> usize {
        self.len
    }
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
}

/// A bounded source writer. Unfinished sources never enter the active tracklist.
pub struct SourceBuilder<T: Track> {
    storage: Arc<Storage>,
    id: u64,
    len: usize,
    batch: Vec<(u64, T)>,
}
impl<T: Track> SourceBuilder<T> {
    pub(crate) fn new(storage: Arc<Storage>) -> Self {
        let id = storage.id();
        Self {
            storage,
            id,
            len: 0,
            batch: Vec::with_capacity(128),
        }
    }
    pub fn push(&mut self, value: T) -> Result<()> {
        self.push_with(|_| value)
    }
    pub fn push_with(&mut self, make: impl FnOnce(u64) -> T) -> Result<()> {
        if self.batch.len() >= 128 {
            self.flush()?;
        }
        let id = self.storage.id();
        self.batch.push((id, make(id)));
        if self.batch.len() == 128 {
            self.flush()?;
        }
        Ok(())
    }
    fn flush(&mut self) -> Result<()> {
        let mut insert = Record::create_many();
        for (i, (id, value)) in self.batch.iter().enumerate() {
            insert = insert.item(
                Record::create()
                    .id(*id as i64)
                    .source(self.id as i64)
                    .ordinal((self.len + i) as i64)
                    .value(serde_json::to_string(value)?),
            );
        }
        let _connection = self.storage.connection.lock().unwrap();
        block_on(insert.exec(&mut self.storage.db.clone()))?;
        self.len += self.batch.len();
        self.batch.clear();
        Ok(())
    }
    pub fn finish(mut self) -> Result<Source<T>> {
        self.flush()?;
        Ok(Source {
            storage: self.storage,
            id: self.id,
            len: self.len,
            marker: PhantomData,
        })
    }
}

impl<T> Clone for Source<T> {
    fn clone(&self) -> Self {
        Self {
            storage: self.storage.clone(),
            id: self.id,
            len: self.len,
            marker: PhantomData,
        }
    }
}
impl<T> std::fmt::Debug for Source<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Source")
            .field("id", &self.id)
            .field("len", &self.len)
            .finish()
    }
}
impl<T> PartialEq for Source<T> {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id && Arc::ptr_eq(&self.storage, &other.storage)
    }
}
