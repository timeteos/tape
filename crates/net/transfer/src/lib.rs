//! Downloading files from other devices, on demand (ADR 0005).
//!
//! What is the same on every platform lives here: the queue, choosing the
//! device to download from, resuming, checking that the file is the one
//! asked for, and the progress shown to the user. What differs is behind
//! three small traits, implemented by the app:
//!
//! - [`Fetcher`]: how bytes get from a peer into a file. **The part that
//!   differs per platform**: on desktop the Rust client of the network
//!   ([`lan::LanFetcher`]); on mobile, later, the system's background
//!   downloader.
//! - [`Store`]: where files live on this device.
//! - [`Sources`]: which devices to ask.

mod downloads;
#[cfg(feature = "lan")]
pub mod lan;

use std::fmt;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;

use tape_core::ops::BlobId;
use tape_network::PeerId;

pub use downloads::{DownloadState, Downloads, Failure, MAX_FAILURES};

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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fetched {
    /// The extension of the peer's file (`flac`), to name ours after it.
    pub extension: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FetchError {
    /// The peer does not have the file.
    NotThere,
    /// The peer cannot be reached, or stopped answering.
    Unreachable,
    Failed(String),
}

impl fmt::Display for FetchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotThere => f.write_str("the device does not have it"),
            Self::Unreachable => f.write_str("the device is not reachable"),
            Self::Failed(message) => f.write_str(message),
        }
    }
}

/// How a file gets from a peer to this device. The only part of
/// downloading that differs per platform.
pub trait Fetcher: Send + Sync + 'static {
    /// Download `blob` from `peer` into `partial`, after what `partial`
    /// already holds (an interrupted download, possibly from another peer:
    /// the content is the same whoever sends it). Nothing to check: the
    /// queue hashes the finished file.
    fn fetch<'a>(
        &'a self,
        peer: &'a PeerId,
        blob: BlobId,
        partial: &'a Path,
    ) -> TransferFuture<'a, Result<Fetched, FetchError>>;
}

/// Where files live on this device.
pub trait Store: Send + Sync + 'static {
    /// This device already has the file.
    fn has<'a>(&'a self, wanted: &'a Wanted) -> TransferFuture<'a, bool>;
    /// Where to download the file. Kept between attempts to resume, so it
    /// must not depend on the attempt.
    fn partial_path(&self, wanted: &Wanted) -> PathBuf;
    /// Take in a downloaded file, checked to be the one wanted: move it to
    /// its place and record that this device has it.
    fn store<'a>(
        &'a self,
        wanted: &'a Wanted,
        partial: PathBuf,
        extension: Option<String>,
    ) -> TransferFuture<'a, Result<(), String>>;
}

/// Which devices to ask for files.
pub trait Sources: Send + Sync + 'static {
    /// The devices to ask, the most likely to answer first.
    fn peers(&self) -> Vec<PeerId>;
}
