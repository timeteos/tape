pub struct Library {
    id: u64,
    name: String,
    created_at: Datetime,
    db_path: Path,
    last_synced: Datetime,
    engine: turso::Database, // connection to the library db
                             // used in the controllers to transform db date into ViewModels
}
