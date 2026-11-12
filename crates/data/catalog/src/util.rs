use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use tape_core::BlobId;
use tape_core::ops::ParseIdError;

use crate::CatalogError;

pub(crate) fn option_id<T>(value: Option<String>) -> Option<T>
where
    T: From<String>,
{
    value.filter(|value| !value.is_empty()).map(T::from)
}

pub(crate) fn invalid_id(error: ParseIdError) -> CatalogError {
    CatalogError::InvalidInput(error.to_string())
}

/// A blob id column that may be NULL (or empty): parsed, or an error.
pub(crate) fn option_blob(value: Option<String>) -> Result<Option<BlobId>, CatalogError> {
    value
        .filter(|value| !value.is_empty())
        .map(|value| BlobId::parse_text(&value).map_err(invalid_id))
        .transpose()
}

pub(crate) fn i64_to_u32(value: i64, column: &str) -> Result<u32, CatalogError> {
    u32::try_from(value)
        .map_err(|_| CatalogError::Database(format!("{column} value out of range: {value}")))
}

pub(crate) fn append_limit_offset(
    sql: &mut String,
    params: &mut Vec<turso::Value>,
    limit: Option<u32>,
    offset: Option<u32>,
) {
    if let Some(limit) = limit {
        sql.push_str(" LIMIT ?");
        params.push(turso::Value::Integer(i64::from(limit)));
    }
    if let Some(offset) = offset {
        if limit.is_none() {
            sql.push_str(" LIMIT -1");
        }
        sql.push_str(" OFFSET ?");
        params.push(turso::Value::Integer(i64::from(offset)));
    }
}

pub(crate) fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

pub(crate) fn create_parent_dir(path: &Path) -> Result<(), CatalogError> {
    if path == Path::new(":memory:") {
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| {
            CatalogError::Database(format!("failed to create catalog directory: {error}"))
        })?;
    }
    Ok(())
}
