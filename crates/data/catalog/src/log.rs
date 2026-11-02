//! The `operations` and `observed` tables: the replicated log.

use libsql::{Connection, params};
use tape_core::ops::wire::{self, OBSERVED_KIND};
use tape_core::ops::{Author, Clock, DeviceId, OpId, Operation, OperationKind, Timestamp};

use crate::CatalogError;

/// Devices are `u64`; SQLite integers are `i64`. Stored bit for bit.
pub(crate) fn device_to_sql(device: DeviceId) -> i64 {
    device.0 as i64
}

pub(crate) fn device_from_sql(value: i64) -> DeviceId {
    DeviceId(value as u64)
}

fn decode(body: &[u8]) -> Result<Operation, CatalogError> {
    wire::decode(body).map_err(|error| CatalogError::Corrupt(format!("stored operation: {error}")))
}

/// Append an operation (already checked to be ready) to the log.
pub(crate) async fn insert(
    connection: &Connection,
    operation: &Operation,
) -> Result<(), CatalogError> {
    let body =
        wire::encode(operation).map_err(|error| CatalogError::InvalidInput(error.to_string()))?;
    connection
        .execute(
            "INSERT INTO operations (device, sequence, timestamp, kind, body) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                device_to_sql(operation.author()),
                i64::from(operation.id.sequence),
                operation.timestamp.0 as i64,
                i64::from(wire::kind_code(&operation.kind)),
                body,
            ],
        )
        .await?;
    record_observed(connection, operation).await
}

/// Keep the author's latest `Observed` clock in the `observed` table.
pub(crate) async fn record_observed(
    connection: &Connection,
    operation: &Operation,
) -> Result<(), CatalogError> {
    if let OperationKind::Observed { clock } = &operation.kind {
        let author = device_to_sql(operation.author());
        connection
            .execute("DELETE FROM observed WHERE author = ?1", [author])
            .await?;
        for (device, sequence) in clock.iter() {
            connection
                .execute(
                    "INSERT INTO observed (author, device, sequence) VALUES (?1, ?2, ?3)",
                    params![author, device_to_sql(device), i64::from(sequence)],
                )
                .await?;
        }
    }
    Ok(())
}

pub(crate) async fn clock(connection: &Connection) -> Result<Clock, CatalogError> {
    let mut rows = connection
        .query(
            "SELECT device, MAX(sequence) FROM operations GROUP BY device",
            (),
        )
        .await?;
    let mut clock = Clock::new();
    while let Some(row) = rows.next().await? {
        let device = device_from_sql(row.get(0)?);
        let sequence: i64 = row.get(1)?;
        clock.observe(OpId::new(device, sequence as u32));
    }
    Ok(clock)
}

/// Up to `limit` operations not in `known`, in appending order (a causal
/// order), and whether more remain.
pub(crate) async fn missing_from(
    connection: &Connection,
    known: &Clock,
    limit: usize,
) -> Result<(Vec<Operation>, bool), CatalogError> {
    // Operations of devices `known` lists are skipped up to its sequence;
    // the condition is built from the clock, which has few entries.
    let mut sql = String::from("SELECT body FROM operations WHERE 1 = 1");
    let mut values: Vec<libsql::Value> = Vec::new();
    for (device, sequence) in known.iter() {
        sql.push_str(" AND NOT (device = ? AND sequence <= ?)");
        values.push(libsql::Value::Integer(device_to_sql(device)));
        values.push(libsql::Value::Integer(i64::from(sequence)));
    }
    sql.push_str(" ORDER BY position LIMIT ?");
    values.push(libsql::Value::Integer(limit as i64 + 1));
    let mut rows = connection
        .query(&sql, libsql::params_from_iter(values))
        .await?;
    let mut operations = Vec::new();
    while let Some(row) = rows.next().await? {
        let body: Vec<u8> = row.get(0)?;
        operations.push(decode(&body)?);
    }
    let more = operations.len() > limit;
    operations.truncate(limit);
    Ok((operations, more))
}

/// Every operation, in appending order.
pub(crate) async fn all(connection: &Connection) -> Result<Vec<Operation>, CatalogError> {
    let mut rows = connection
        .query("SELECT body FROM operations ORDER BY position", ())
        .await?;
    let mut operations = Vec::new();
    while let Some(row) = rows.next().await? {
        let body: Vec<u8> = row.get(0)?;
        operations.push(decode(&body)?);
    }
    Ok(operations)
}

/// The author of this device's next operations, from what the log holds.
pub(crate) async fn restore_author(
    connection: &Connection,
    device: DeviceId,
) -> Result<Author, CatalogError> {
    let applied = clock(connection).await?;
    let mut rows = connection
        .query(
            "SELECT body FROM operations WHERE device = ?1 AND kind = ?2 ORDER BY sequence DESC LIMIT 1",
            params![device_to_sql(device), i64::from(OBSERVED_KIND)],
        )
        .await?;
    let last_observed = match rows.next().await? {
        Some(row) => {
            let body: Vec<u8> = row.get(0)?;
            let operation = decode(&body)?;
            match operation.kind {
                OperationKind::Observed { clock } => Some((clock, operation.id.sequence)),
                _ => None,
            }
        }
        None => None,
    };
    let mut rows = connection
        .query("SELECT COALESCE(MAX(timestamp), 0) FROM operations", ())
        .await?;
    let latest = match rows.next().await? {
        Some(row) => Timestamp(row.get::<i64>(0)? as u64),
        None => Timestamp(0),
    };
    Ok(Author::restore(device, applied, last_observed, latest))
}

/// What the author of `operation` had seen: its latest `Observed` (from the
/// `observed` table, which holds it as long as `operation` is not applied)
/// plus its own previous operations.
pub(crate) async fn basis(
    connection: &Connection,
    operation: &Operation,
) -> Result<Clock, CatalogError> {
    let author = operation.author();
    let mut rows = connection
        .query(
            "SELECT device, sequence FROM observed WHERE author = ?1",
            [device_to_sql(author)],
        )
        .await?;
    let mut basis = Clock::new();
    while let Some(row) = rows.next().await? {
        let device = device_from_sql(row.get(0)?);
        let sequence: i64 = row.get(1)?;
        basis.observe(OpId::new(device, sequence as u32));
    }
    basis.set(author, operation.id.sequence - 1);
    Ok(basis)
}
