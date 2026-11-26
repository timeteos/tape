//! The tracklist's disk-backed sources, unified playback sequence and saved head.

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
pub(crate) struct Sequence {
    #[key]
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

pub(crate) const VERSION: i64 = 2;
