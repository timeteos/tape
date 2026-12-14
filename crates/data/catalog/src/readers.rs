//! Connections for reads.
//!
//! A Turso connection runs one statement step at a time: two tasks using
//! the same connection at once (on different threads) get "concurrent use
//! forbidden". Writes have one connection, used under the catalog's lock;
//! reads take a connection of a small pool for as long as their rows are
//! read, and give it back. Readers see what is committed, never the
//! transaction a write has open.

use std::ops::Deref;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use tokio::sync::watch;
use turso::{Connection, Database, IntoParams, Row, Rows};

use crate::CatalogError;

/// Shared gate held while an interrupted `fill_bulk` is finalizing
/// (`synchronous = FULL`, indexes, views, search). Callers wait on it so
/// neither reads nor writes observe a half-restored catalog.
pub(crate) type BulkRecovery = Arc<Mutex<Option<watch::Receiver<bool>>>>;

pub(crate) async fn wait_for_bulk_recovery(gate: &BulkRecovery) {
    loop {
        let rx = gate.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let Some(mut rx) = rx else {
            return;
        };
        if *rx.borrow() {
            return;
        }
        if rx.changed().await.is_err() {
            return;
        }
    }
}

/// How long a statement waits for a lock another connection holds.
pub(crate) const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

/// Idle connections kept; a burst of reads beyond it opens (and closes)
/// more.
const IDLE_KEPT: usize = 8;

struct Pool {
    database: Database,
    idle: Mutex<Vec<Connection>>,
    bulk_recovery: BulkRecovery,
}

#[derive(Clone)]
pub(crate) struct Readers {
    pool: Arc<Pool>,
}

impl Readers {
    pub(crate) fn new(database: Database, bulk_recovery: BulkRecovery) -> Self {
        Self {
            pool: Arc::new(Pool {
                database,
                idle: Mutex::new(Vec::new()),
                bulk_recovery,
            }),
        }
    }

    /// A connection for reads, back in the pool when dropped.
    pub(crate) async fn lease(&self) -> Result<Reader, CatalogError> {
        wait_for_bulk_recovery(&self.pool.bulk_recovery).await;
        let idle = self
            .pool
            .idle
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pop();
        let connection = match idle {
            Some(connection) => connection,
            None => {
                let connection = self.pool.database.connect()?;
                connection.busy_timeout(BUSY_TIMEOUT)?;
                connection
            }
        };
        Ok(Reader {
            connection: Some(connection),
            pool: Arc::clone(&self.pool),
        })
    }

    /// Run a query on a pooled connection, which stays out of the pool
    /// until the rows are dropped.
    pub(crate) async fn query(
        &self,
        sql: impl AsRef<str>,
        params: impl IntoParams,
    ) -> Result<ReadRows, CatalogError> {
        let reader = self.lease().await?;
        let rows = reader.query(sql, params).await?;
        Ok(ReadRows {
            rows,
            _reader: reader,
        })
    }

    /// Run a fixed-shape query using the pooled connection's statement cache.
    pub(crate) async fn query_cached(
        &self,
        sql: impl AsRef<str>,
        params: impl IntoParams,
    ) -> Result<ReadRows, CatalogError> {
        let reader = self.lease().await?;
        let mut statement = reader.prepare_cached(sql.as_ref()).await?;
        let rows = statement.query(params).await?;
        Ok(ReadRows {
            rows,
            _reader: reader,
        })
    }

    /// Run a query using the statement cache only when `cacheable` is true
    /// (bounded/fixed SQL shapes), avoiding unbounded cache growth for
    /// variable-length `IN (...)` lists or arbitrary filter trees.
    pub(crate) async fn query_maybe_cached(
        &self,
        sql: impl AsRef<str>,
        params: impl IntoParams,
        cacheable: bool,
    ) -> Result<ReadRows, CatalogError> {
        if cacheable {
            self.query_cached(sql, params).await
        } else {
            self.query(sql, params).await
        }
    }
}

/// A pooled connection.
pub(crate) struct Reader {
    connection: Option<Connection>,
    pool: Arc<Pool>,
}

impl Deref for Reader {
    type Target = Connection;

    fn deref(&self) -> &Connection {
        self.connection.as_ref().expect("a leased connection")
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        if let Some(connection) = self.connection.take() {
            let mut idle = self
                .pool
                .idle
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if idle.len() < IDLE_KEPT {
                idle.push(connection);
            }
        }
    }
}

/// Rows of a query, holding the connection they are read on.
pub(crate) struct ReadRows {
    rows: Rows,
    _reader: Reader,
}

impl ReadRows {
    pub(crate) async fn next(&mut self) -> Result<Option<Row>, turso::Error> {
        self.rows.next().await
    }
}
