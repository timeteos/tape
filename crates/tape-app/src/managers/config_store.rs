use std::path::PathBuf;
use std::sync::Arc;

use super::LibraryInfo;

#[derive(Clone)]
#[allow(dead_code)]
pub(crate) struct ConfigStore {
    pub db_path: PathBuf,
    pub(crate) connection: Arc<libsql::Connection>,
}

#[allow(dead_code)]
impl ConfigStore {
    pub(crate) async fn open(db_path: PathBuf) -> Result<Self, libsql::Error> {
        let database = libsql::Builder::new_local(db_path.clone()).build().await?;
        let connection = database.connect()?;
        Ok(Self {
            db_path,
            connection: Arc::new(connection),
        })
    }

    pub fn libraries(&self) -> Vec<LibraryInfo> {
        let _connection = self.connection.clone();
        todo!()
    }


    
    pub fn create(&self, imports ?) -> Library {
        todo!()
    }
    
    pub fn replicate(&self, _origin: LibraryInfo, _user_entered_code: String) -> Library {
        todo!()
    }

    pub fn delete_library(&self, _lib_id: i64) -> bool {
        todo!()
    }

    // User settings and app-state persistence belong here too.
}
