use std::fmt;

use tape_core::ops::{InvalidOperation, OpId, WriteError};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CatalogError {
    Database(String),
    Schema(String),
    InvalidInput(String),
    NotFound(String),
    /// This device cannot write (its clock is far behind what it has seen).
    Write(WriteError),
    /// A received operation can never be applied.
    InvalidOperation(OpId, InvalidOperation),
    /// A received operation arrived before something it depends on.
    NotReady(OpId),
    /// A stored operation could not be decoded.
    Corrupt(String),
}

impl fmt::Display for CatalogError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Database(message)
            | Self::Schema(message)
            | Self::InvalidInput(message)
            | Self::NotFound(message)
            | Self::Corrupt(message) => f.write_str(message),
            Self::Write(error) => write!(f, "{error}"),
            Self::InvalidOperation(id, error) => write!(f, "operation {id}: {error}"),
            Self::NotReady(id) => write!(f, "operation {id} arrived before its dependencies"),
        }
    }
}

impl std::error::Error for CatalogError {}

impl From<turso::Error> for CatalogError {
    fn from(error: turso::Error) -> Self {
        Self::Database(format!("turso error: {error}"))
    }
}

impl From<toasty::Error> for CatalogError {
    fn from(error: toasty::Error) -> Self {
        Self::Database(error.to_string())
    }
}
