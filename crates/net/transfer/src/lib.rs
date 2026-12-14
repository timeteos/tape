//! Downloading files from other devices, on demand (ADR 0005, section 4):
//! the part that is the same on every platform, around the platform's
//! [`Downloader`](tape_downloader::Downloader).
//!
//! - [`tickets`]: the ticket protocol, `tape.tickets/0`, both sides. A
//!   device asks a member for a ticket for a list of files; the member
//!   answers which it has; each file is then downloaded from
//!   `https://<member>/t/<token>/<blob>`, the only way files are sent.
//! - [`Downloads`]: one for the device, whichever library asked. Asks the
//!   members in turn, hands the files to the downloader, checks each
//!   finished file (size, then BLAKE3) and has the store take it in, and
//!   reports where the downloads stand. It reacts to the downloader's
//!   events: a mobile system may finish a file after the app was killed, so
//!   nothing waits on a download.
//!
//! What it needs of the app is behind traits: [`Store`] (the device
//! storage and where files go), [`Sources`] (whom to ask, for which
//! library: given with each request), [`Shelf`] (what this device serves).

mod downloads;
pub mod tickets;

use std::future::Future;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::pin::Pin;

use tape_core::ops::BlobId;
use tape_network::PeerId;

pub use downloads::{DownloadState, Downloads, FailedFile, MAX_FAILURES, MAX_FINISHED, NO_SPACE};
pub use tickets::TicketDesk;

pub type TransferFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// What a file is for, so that the store puts it in the right place.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FileKind {
    Audio,
    Artwork,
}

/// A file to download: its id (the BLAKE3 hash of its content), what it
/// is, and its size, known from the library.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Wanted {
    pub blob: BlobId,
    pub kind: FileKind,
    pub size: u64,
}

/// A row of the device storage that says `downloading`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InProgress {
    pub blob: BlobId,
    pub kind: FileKind,
    pub path: PathBuf,
    pub size: u64,
}

/// The device storage, as downloads need it. Its rows are the persisted
/// queue: a file being downloaded has a `downloading` row, whatever
/// happens to the app meanwhile.
pub trait Store: Send + Sync + 'static {
    /// Of these files, those this device has never seen: no row. A file
    /// reported missing is not downloaded by itself (ADR 0005, section 3).
    fn absent(&self, wanted: Vec<Wanted>) -> TransferFuture<'_, Vec<Wanted>>;
    /// Where to write the file, in the app's folders.
    fn destination(&self, wanted: &Wanted, extension: Option<&str>) -> PathBuf;
    /// Claim these destinations before handing the jobs to the downloader.
    /// Results are in input order, false if the blob already has a row.
    fn begin_many<'a>(
        &'a self,
        files: &'a [(Wanted, PathBuf)],
    ) -> TransferFuture<'a, Result<Vec<bool>, String>>;
    /// Check the completed file and optionally prepare derived files.
    /// Called by a bounded settlement worker before the row becomes present.
    fn verify<'a>(&'a self, row: &'a InProgress) -> TransferFuture<'a, bool> {
        Box::pin(is_file_of(&row.path, row.blob, row.size))
    }
    /// Make the verified files present wherever the row still describes
    /// the download. The store cleans up any displaced download.
    fn finish_many<'a>(&'a self, files: &'a [InProgress])
    -> TransferFuture<'a, Result<(), String>>;
    /// The download will not end well: delete its file and its row. Only if
    /// its row still says `downloading`.
    fn abandon(&self, blob: BlobId, kind: FileKind) -> TransferFuture<'_, ()>;
    /// Every row that says `downloading`.
    fn in_progress(&self) -> TransferFuture<'_, Vec<InProgress>>;
    /// This file's row, if it says `downloading`.
    fn downloading(&self, blob: BlobId) -> TransferFuture<'_, Option<InProgress>>;
    /// Files entered the queue (requested, waiting for a ticket).
    fn queued(&self, _blobs: &[BlobId]) {}
    /// Files left the queue before starting (cancelled, failed, or already present).
    fn dequeued(&self, _blobs: &[BlobId]) {}
    /// A file handed to the downloader began transferring bytes.
    fn started(&self, _blob: BlobId) {}
}

/// Whom to ask for files, and for which library: given with each request
/// ([`Downloads::request`]), kept by each file it queued.
pub trait Sources: Send + Sync + 'static {
    /// The library tickets are asked for.
    fn library(&self) -> String;
    /// The members to ask, the most likely to answer first.
    fn peers(&self) -> Vec<PeerId>;
    /// Where a member listens: its ticket URLs point there.
    fn address(&self, peer: &PeerId) -> Option<SocketAddr>;
    /// A member failed us (no answer, a transfer cut short). It may be gone:
    /// worth checking now, without waiting.
    fn member_failed(&self, _peer: &PeerId) {}
    /// Asked by the app itself, not by the user, and asked again later: its
    /// files that fail leave the queue without being kept in the failures.
    fn background(&self) -> bool {
        false
    }
}

/// What this device serves to ticket holders.
pub trait Shelf: Send + Sync + 'static {
    /// The open library's id: tickets are only given for it.
    fn library(&self) -> String;
    /// Of these files, those the open library uses and this device has,
    /// with the extension of each.
    fn offer(&self, blobs: Vec<BlobId>) -> TransferFuture<'_, Vec<(BlobId, Option<String>)>>;
    /// Where the file is, if this device has it.
    fn locate(&self, blob: BlobId) -> TransferFuture<'_, Option<PathBuf>>;
    /// Whether `peer` may still download: a member of the open library.
    fn is_member(&self, peer: &PeerId) -> bool;
}

/// Whether the file at `path` has `size` bytes and hashes to `blob`. Read
/// on a blocking thread.
pub async fn is_file_of(path: &Path, blob: BlobId, size: u64) -> bool {
    let path = path.to_owned();
    tokio::task::spawn_blocking(move || blob.is_content_of(&path, size))
        .await
        .unwrap_or(false)
}

/// An extension a peer sent, if it is safe to put in a file name: short,
/// letters and digits, lowercased.
pub fn sanitize_extension(extension: &str) -> Option<String> {
    let valid = !extension.is_empty()
        && extension.len() <= 8
        && extension.chars().all(|c| c.is_ascii_alphanumeric());
    valid.then(|| extension.to_ascii_lowercase())
}
