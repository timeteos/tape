use std::fmt;

use tape_core::legacy::{CatalogError as CoreCatalogError, OpId};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CatalogError {
    Core(CoreCatalogError),
    Store(String),
    Database(String),
    Schema(String),
    InvalidInput(String),
    NotFound(String),
    Conflict(String),
    MissingDependencies { operation_id: OpId, message: String },
    Serialization(String),
}

impl fmt::Display for CatalogError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Core(error) => write!(f, "core catalog error: {error:?}"),
            Self::Store(message)
            | Self::Database(message)
            | Self::Schema(message)
            | Self::InvalidInput(message)
            | Self::NotFound(message)
            | Self::Conflict(message)
            | Self::Serialization(message) => f.write_str(message),
            Self::MissingDependencies { message, .. } => f.write_str(message),
        }
    }
}

impl std::error::Error for CatalogError {}

impl From<libsql::Error> for CatalogError {
    fn from(error: libsql::Error) -> Self {
        Self::Database(format!("libsql error: {error}"))
    }
}

impl From<serde_json::Error> for CatalogError {
    fn from(error: serde_json::Error) -> Self {
        Self::Serialization(format!("serde error: {error}"))
    }
}
