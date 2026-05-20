use std::path::PathBuf;
use std::time::SystemTime;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Library {
    pub id: u64,
    pub name: String,
    pub created_at: SystemTime,
    pub db_path: PathBuf,
    pub last_synced: Option<SystemTime>,
}
