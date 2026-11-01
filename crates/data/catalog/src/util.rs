use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use tape_core::legacy::TrackSource;

use crate::CatalogError;

pub(crate) fn source_from_row(
    _kind: String,
    payload: Option<String>,
) -> Result<TrackSource, CatalogError> {
    match payload {
        Some(payload) => Ok(serde_json::from_str(&payload)?),
        None => Ok(TrackSource::Missing),
    }
}

pub(crate) fn option_id<T>(value: Option<String>) -> Option<T>
where
    T: From<String>,
{
    value.filter(|value| !value.is_empty()).map(T::from)
}

pub(crate) fn i64_to_u32(value: i64, column: &str) -> Result<u32, CatalogError> {
    u32::try_from(value)
        .map_err(|_| CatalogError::Database(format!("{column} value out of range: {value}")))
}

pub(crate) fn append_limit_offset(
    sql: &mut String,
    params: &mut Vec<libsql::Value>,
    limit: Option<u32>,
    offset: Option<u32>,
) {
    if let Some(limit) = limit {
        sql.push_str(" LIMIT ?");
        params.push(libsql::Value::Integer(i64::from(limit)));
    }
    if let Some(offset) = offset {
        if limit.is_none() {
            sql.push_str(" LIMIT -1");
        }
        sql.push_str(" OFFSET ?");
        params.push(libsql::Value::Integer(i64::from(offset)));
    }
}

pub(crate) fn sort_key(value: &str) -> String {
    value.trim().to_lowercase()
}

pub(crate) fn now_ms() -> Result<i64, CatalogError> {
    let duration = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|error| {
            CatalogError::Database(format!("system clock before unix epoch: {error}"))
        })?;
    Ok(duration.as_millis() as i64)
}

pub(crate) fn create_parent_dir(path: &Path) -> Result<(), CatalogError> {
    if path == Path::new(":memory:") {
        return Ok(());
    }

    if let Some(parent) = path.parent() {
        if !parent.exists() {
            eprintln!(
                "[tape-catalog] catalog directory does not exist, creating {}",
                parent.display()
            );
        }
        std::fs::create_dir_all(parent).map_err(|error| {
            CatalogError::Database(format!("failed to create catalog directory: {error}"))
        })?;
    }

    Ok(())
}
