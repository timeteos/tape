use libsql::{Connection, Transaction, params};
use tape_core::DeviceId;
use tape_core::legacy::{OpId, Operation, VersionVector};

use crate::CatalogError;

pub(crate) async fn insert_operation(
    tx: &Transaction,
    operation: &Operation,
    timestamp_ms: i64,
) -> Result<(), CatalogError> {
    let payload = serde_json::to_string(operation)?;
    tx.execute(
        r#"
        INSERT INTO operations (device_id, sequence, timestamp_ms, payload)
        VALUES (?1, ?2, ?3, ?4)
        "#,
        params![
            operation.id.device_id.0.as_str(),
            operation.id.sequence as i64,
            timestamp_ms,
            payload,
        ],
    )
    .await?;
    Ok(())
}

pub(crate) async fn operation_exists(
    connection: &Connection,
    op_id: &OpId,
) -> Result<bool, CatalogError> {
    let mut rows = connection
        .query(
            "SELECT 1 FROM operations WHERE device_id = ?1 AND sequence = ?2 LIMIT 1",
            params![op_id.device_id.0.as_str(), op_id.sequence as i64],
        )
        .await?;
    Ok(rows.next().await?.is_some())
}

pub(crate) async fn tx_operation_exists(
    tx: &Transaction,
    operation: &Operation,
) -> Result<bool, CatalogError> {
    let mut rows = tx
        .query(
            "SELECT 1 FROM operations WHERE device_id = ?1 AND sequence = ?2 LIMIT 1",
            params![
                operation.id.device_id.0.as_str(),
                operation.id.sequence as i64
            ],
        )
        .await?;
    Ok(rows.next().await?.is_some())
}

pub(crate) async fn next_sequence(
    connection: &Connection,
    device_id: &DeviceId,
) -> Result<u64, CatalogError> {
    let mut rows = connection
        .query(
            "SELECT COALESCE(MAX(sequence), 0) FROM operations WHERE device_id = ?1",
            params![device_id.0.as_str()],
        )
        .await?;
    let Some(row) = rows.next().await? else {
        return Ok(1);
    };
    let current: i64 = row.get(0)?;
    Ok(current as u64 + 1)
}

pub(crate) async fn current_clock(connection: &Connection) -> Result<VersionVector, CatalogError> {
    let mut rows = connection
        .query(
            "SELECT device_id, MAX(sequence) FROM operations GROUP BY device_id",
            (),
        )
        .await?;
    let mut clock = VersionVector::default();
    while let Some(row) = rows.next().await? {
        let device_id: String = row.get(0)?;
        let sequence: i64 = row.get(1)?;
        clock.by_device.insert(DeviceId(device_id), sequence as u64);
    }
    Ok(clock)
}
