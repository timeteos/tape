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

use turso::{Connection, Database, IntoParams, Row, Rows};

use crate::CatalogError;

/// How long a statement waits for a lock another connection holds.
pub(crate) const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

/// Idle connections kept; a burst of reads beyond it opens (and closes)
/// more.
const IDLE_KEPT: usize = 8;

struct Pool {
    database: Database,
    idle: Mutex<Vec<Connection>>,
}

#[derive(Clone)]
pub(crate) struct Readers {
    pool: Arc<Pool>,
}

impl Readers {
    pub(crate) fn new(database: Database) -> Self {
        Self {
            pool: Arc::new(Pool {
                database,
                idle: Mutex::new(Vec::new()),
            }),
        }
    }

    /// A connection for reads, back in the pool when dropped.
    pub(crate) fn lease(&self) -> Result<Reader, CatalogError> {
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
        let reader = self.lease()?;
        let rows = reader.query(sql, params).await?;
        Ok(ReadRows {
            rows,
            _reader: reader,
        })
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
