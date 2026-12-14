//! The device database, shared by file storage and the app's config store.

use std::{path::Path, sync::Arc};

use crate::StorageError;

#[derive(toasty::Model)]
#[table = "storage"]
pub(crate) struct FileRow {
    #[key]
    // Bind the digest directly for bulk audio and artwork lookups.
    pub(crate) blob_id: Vec<u8>,
    #[index]
    pub(crate) path: String,
    pub(crate) status: String,
    pub(crate) size: i64,
    /// The pixel size of an image file, null for audio.
    pub(crate) width: Option<i64>,
    pub(crate) height: Option<i64>,
}

#[derive(toasty::Model)]
#[table = "imported_sources"]
pub(crate) struct SourceRow {
    #[key]
    pub(crate) path: String,
    pub(crate) size: i64,
    pub(crate) modified: i64,
    pub(crate) blob_id: Vec<u8>,
}

#[derive(toasty::Model)]
#[table = "config_store_meta"]
pub struct ConfigEntry {
    #[key]
    pub key: String,
    pub value: String,
}

#[derive(toasty::Model)]
#[table = "libraries"]
pub struct LibraryRow {
    #[key]
    #[auto(increment)]
    pub id: i64,
    pub name: String,
    #[unique]
    pub db_path: String,
    pub created_at_ms: i64,
    pub last_synced_ms: Option<i64>,
    pub library_id: String,
}

#[derive(toasty::Model)]
#[table = "peer_addresses"]
#[key(peer, rank)]
pub struct PeerAddress {
    pub peer: String,
    pub rank: i64,
    pub address: String,
}

const VERSION: i64 = 0;

pub(crate) async fn open(path: &Path) -> Result<(toasty::Db, turso::Connection), StorageError> {
    let path = path
        .to_str()
        .ok_or_else(|| StorageError("device database path is not UTF-8".into()))?;
    let database = turso::Builder::new_local(path).build().await?;
    let conn = Arc::new(database.connect()?);
    conn.busy_timeout(std::time::Duration::from_secs(5))?;
    let db = tape_db::attach(
        conn.clone(),
        toasty::models!(FileRow, SourceRow, ConfigEntry, LibraryRow, PeerAddress),
    )
    .await?;
    tape_db::initialize(&conn, &db, VERSION).await?;
    let reader = database.connect()?;
    reader.busy_timeout(std::time::Duration::from_secs(5))?;
    Ok((db, reader))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn zero_version_distinguishes_new_reopened_and_unrelated_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("device.db");
        {
            let (_, conn) = open(&path).await.unwrap();
            conn.execute(
                "INSERT INTO config_store_meta (key, value) VALUES ('probe', 'kept')",
                (),
            )
            .await
            .unwrap();
        }
        {
            let (_, conn) = open(&path).await.unwrap();
            let mut rows = conn
                .query(
                    "SELECT value FROM config_store_meta WHERE key = 'probe'",
                    (),
                )
                .await
                .unwrap();
            assert_eq!(
                rows.next()
                    .await
                    .unwrap()
                    .unwrap()
                    .get::<String>(0)
                    .unwrap(),
                "kept"
            );
        }
        let other = dir.path().join("other.db");
        {
            let db = turso::Builder::new_local(other.to_str().unwrap())
                .build()
                .await
                .unwrap();
            db.connect()
                .unwrap()
                .execute("CREATE TABLE unrelated (id INTEGER)", ())
                .await
                .unwrap();
        }
        assert!(open(&other).await.is_err());
    }
}
