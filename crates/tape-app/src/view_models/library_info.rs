use std::path::PathBuf;

use super::replication::ReplicationViewModel;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LibraryInfoViewModel {
    pub device_name: String,
    pub device_id: String,
    pub library_name: String,
    pub is_main_node: bool,
    pub local_storage_bytes: u64,
    pub database_path: PathBuf,
    pub files_path: PathBuf,
    pub last_error: Option<String>,
    pub replication: ReplicationViewModel,
}

impl Default for LibraryInfoViewModel {
    fn default() -> Self {
        Self {
            device_name: String::new(),
            device_id: String::new(),
            library_name: "Tape Library".to_owned(),
            is_main_node: true,
            local_storage_bytes: 0,
            database_path: PathBuf::new(),
            files_path: PathBuf::new(),
            last_error: None,
            replication: ReplicationViewModel::default(),
        }
    }
}
