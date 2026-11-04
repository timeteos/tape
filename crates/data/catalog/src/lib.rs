//! One library on this device: its operation log and the SQL tables
//! projected from it (ADR 0001, docs/operations.md).

mod catalog;
mod derived;
mod error;
mod files;
mod log;
mod projection;
mod query_sql;
pub mod schema;
mod types;
mod util;

pub use catalog::{Catalog, CatalogOperationEvent};
pub use error::CatalogError;
pub use types::{
    CatalogConfig, CatalogTrackRow, Device, FileRole, LibraryInfo, LocalDeviceInfo, NeededFile,
    Tag, TagUsage, Track,
};
