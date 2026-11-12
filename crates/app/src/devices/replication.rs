//! The adapter between the catalog and the replication protocol: the
//! catalog's log seen as a `tape_replication::OpLog` (ADR 0002, rule 2:
//! protocol crates do not depend on storage crates).
//!
//! `crate::devices::sync` uses it to replicate the open library over the LAN
//! network; `tests` below replicates real catalogs over the simulated
//! network. [`crate::Library::replication_log`] gives the log of the open
//! library.

use tape_catalog::Catalog;
use tape_core::ops::{Clock, Operation};
use tape_replication::{LogError, OpLog, Page};

pub struct CatalogLog(Catalog);

impl CatalogLog {
    pub fn new(catalog: Catalog) -> Self {
        Self(catalog)
    }
}

fn log_error(error: tape_catalog::CatalogError) -> LogError {
    LogError(error.to_string())
}

impl OpLog for CatalogLog {
    async fn clock(&self) -> Result<Clock, LogError> {
        self.0.clock().await.map_err(log_error)
    }

    async fn missing_from(&self, known: &Clock, limit: usize) -> Result<Page, LogError> {
        let (operations, more) = self.0.missing_from(known, limit).await.map_err(log_error)?;
        Ok(Page { operations, more })
    }

    async fn append(&self, operations: Vec<Operation>) -> Result<(), LogError> {
        self.0.append(operations).await.map(drop).map_err(log_error)
    }
}

#[cfg(test)]
mod tests;
