//! The `operations` table: the replicated log, stored as received. What
//! the operations do to the other tables is [`crate::projection`].

use tape_core::ops::wire::{self, OBSERVED_KIND};
use tape_core::ops::{Author, Clock, DeviceId, OpId, Operation, OperationKind, Timestamp};
use turso::{Connection, params};

use crate::CatalogError;

/// Devices are `u64`; SQLite integers are `i64`. Stored bit for bit.
pub(crate) fn device_to_sql(device: DeviceId) -> i64 {
    device.0 as i64
}

pub(crate) fn device_from_sql(value: i64) -> DeviceId {
    DeviceId(value as u64)
}

pub(crate) fn decode_row(row: &turso::Row) -> Result<Operation, CatalogError> {
    let device = device_from_sql(row.get(0)?);
    let sequence = u32::try_from(row.get::<i64>(1)?)
        .map_err(|_| CatalogError::Corrupt("stored operation: sequence out of range".into()))?;
    let timestamp = Timestamp(row.get::<i64>(2)? as u64);
    let kind_code = u8::try_from(row.get::<i64>(3)?)
        .map_err(|_| CatalogError::Corrupt("stored operation: kind out of range".into()))?;
    let body: Vec<u8> = row.get(4)?;
    let kind = wire::decode_payload(kind_code, &body)
        .map_err(|error| CatalogError::Corrupt(format!("stored operation: {error}")))?;
    Ok(Operation {
        id: OpId::new(device, sequence),
        timestamp,
        kind,
    })
}

/// Append an operation (already checked to be ready) to the log.
pub(crate) async fn insert(
    connection: &Connection,
    operation: &Operation,
) -> Result<(), CatalogError> {
    let body = wire::encode_payload(&operation.kind)
        .map_err(|error| CatalogError::InvalidInput(error.to_string()))?;
    connection
        .prepare_cached(
            "INSERT INTO operations (device, sequence, timestamp, kind, body) VALUES (?1, ?2, ?3, ?4, ?5)",
        )
        .await?
        .execute(
            params![
                device_to_sql(operation.author()),
                i64::from(operation.id.sequence),
                operation.timestamp.0 as i64,
                i64::from(wire::kind_code(&operation.kind)),
                body,
            ],
        )
        .await?;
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
    local: &Clock,
    known: &Clock,
    limit: usize,
) -> Result<(Vec<Operation>, bool), CatalogError> {
    // Sequences are contiguous per author and were appended in sequence
    // order. Seek directly to each author's first unseen operation.
    let mut first = None::<i64>;
    let mut seek = connection
        .prepare_cached("SELECT position FROM operations WHERE device = ?1 AND sequence = ?2")
        .await?;
    for (device, sequence) in local.iter() {
        let seen = known.get(device);
        if seen < sequence {
            let mut rows = seek
                .query(params![device_to_sql(device), i64::from(seen) + 1])
                .await?;
            let row = rows.next().await?.ok_or_else(|| {
                CatalogError::Corrupt(format!(
                    "missing operation {} in the log",
                    OpId::new(device, seen + 1)
                ))
            })?;
            let position = row.get::<i64>(0)?;
            first = Some(first.map_or(position, |previous| position.min(previous)));
        }
    }
    let Some(first) = first else {
        return Ok((Vec::new(), false));
    };

    // Operations of devices `known` lists are skipped up to its sequence;
    // the condition is built from the clock, which has few entries.
    let mut sql = String::from(
        "SELECT device, sequence, timestamp, kind, body FROM operations WHERE position >= ?",
    );
    let mut values = vec![turso::Value::Integer(first)];
    for (device, sequence) in known.iter() {
        sql.push_str(" AND NOT (device = ? AND sequence <= ?)");
        values.push(turso::Value::Integer(device_to_sql(device)));
        values.push(turso::Value::Integer(i64::from(sequence)));
    }
    sql.push_str(" ORDER BY position LIMIT ?");
    values.push(turso::Value::Integer(
        limit.saturating_add(1).min(i64::MAX as usize) as i64,
    ));
    let mut rows = connection
        .prepare_cached(&sql)
        .await?
        .query(turso::params_from_iter(values))
        .await?;
    let mut operations = Vec::new();
    while let Some(row) = rows.next().await? {
        operations.push(decode_row(&row)?);
    }
    let more = operations.len() > limit;
    operations.truncate(limit);
    Ok((operations, more))
}

/// Every operation, in appending order.
pub(crate) async fn all(connection: &Connection) -> Result<Vec<Operation>, CatalogError> {
    let mut rows = connection
        .query(
            "SELECT device, sequence, timestamp, kind, body FROM operations ORDER BY position",
            (),
        )
        .await?;
    let mut operations = Vec::new();
    while let Some(row) = rows.next().await? {
        operations.push(decode_row(&row)?);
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
            "SELECT sequence, body FROM operations WHERE device = ?1 AND kind = ?2 ORDER BY sequence DESC LIMIT 1",
            params![device_to_sql(device), i64::from(OBSERVED_KIND)],
        )
        .await?;
    let last_observed = match rows.next().await? {
        Some(row) => {
            let sequence = u32::try_from(row.get::<i64>(0)?).map_err(|_| {
                CatalogError::Corrupt("stored operation: sequence out of range".into())
            })?;
            let body: Vec<u8> = row.get(1)?;
            let kind = wire::decode_payload(OBSERVED_KIND, &body)
                .map_err(|error| CatalogError::Corrupt(format!("stored operation: {error}")))?;
            match kind {
                OperationKind::Observed { clock } => Some((clock, sequence)),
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
