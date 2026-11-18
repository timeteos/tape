//! The tracklist's disk-backed sources, playback order and saved head.

#[derive(toasty::Model)]
#[table = "records"]
#[unique(source, ordinal)]
pub(crate) struct Record {
    #[key]
    pub(crate) id: i64,
    pub(crate) source: Option<i64>,
    pub(crate) ordinal: Option<i64>,
    #[index]
    pub(crate) value: String,
}

#[derive(toasty::Model)]
#[table = "sequence"]
#[key(lane, pos)]
pub(crate) struct Sequence {
    pub(crate) lane: i64,
    pub(crate) pos: i64,
    #[index]
    pub(crate) record: i64,
}

#[derive(toasty::Model)]
#[table = "state"]
pub(crate) struct SavedState {
    #[key]
    pub(crate) id: i64,
    pub(crate) value: String,
}

pub(crate) const VERSION: i64 = 1;

// Scratch space used only while applying a shuffle to the active sequence.
pub(crate) const REORDER_SQL: &str =
    "CREATE TEMP TABLE IF NOT EXISTS reorder(pos INTEGER PRIMARY KEY, record INTEGER)";
