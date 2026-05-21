use std::path::PathBuf;
use std::sync::Arc;
use std::time::SystemTime;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LibraryInfo {
    pub id: u64,
    pub name: String,
    pub created_at: SystemTime,
    pub db_path: PathBuf,
    pub last_synced: Option<SystemTime>,
}

#[derive(Clone)]
pub struct Library {
    pub info: LibraryInfo,
    pub(crate) connection: Arc<libsql::Connection>,
}

impl Library {
    pub(crate) fn new(info: LibraryInfo, connection: libsql::Connection) -> Self {
        Self {
            info,
            connection: Arc::new(connection),
        }
    }

    pub async fn open(info: LibraryInfo) -> Result<Self, libsql::Error> {
        let database = libsql::Builder::new_local(info.db_path.clone())
            .build()
            .await?;
        let connection = database.connect()?;
        Ok(Self::new(info, connection))
    }
}
