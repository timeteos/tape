//! The platform's downloader (ADR 0005, section 2): the one part of
//! downloading that differs per platform, behind one trait.
//!
//! A mobile system downloads in the background: the app hands it jobs, the
//! system runs them, maybe after the app was killed, and tells the app when
//! each ends, maybe at its next start. Every platform follows that model,
//! the desktop included, so the app holds an `Arc<dyn Downloader>` and does
//! not know which one it has:
//!
//! - desktop: [`desktop::DesktopDownloader`], a plain HTTPS client run by
//!   the app, which dies with the process;
//! - Android and iOS, later: WorkManager and a background `URLSession`,
//!   reached through their Rust side here. Until they exist, [`platform`]
//!   gives the desktop one on every platform (it works while the app is in
//!   the foreground).
//!
//! A downloader carries bytes and nothing else: it does not check files,
//! pick peers or retry (`tape-transfer` does). A failed or cancelled job
//! deletes what it wrote.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use tape_core::ops::BlobId;
use tokio::sync::{mpsc, watch};

pub mod desktop;

/// A file to download.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Job {
    /// The job is named by its file: one job per file at a time.
    pub id: BlobId,
    /// A ticket URL, `https://<address>/t/<token>/<blob>`.
    pub url: String,
    /// Where to write it, in the app's folders. Written directly there:
    /// the device storage says whether it may be read.
    pub destination: PathBuf,
    /// Its size: a downloader that can stops beyond it.
    pub size: u64,
}

/// How a job ended. Every job submitted ends with exactly one event, even
/// when it ended while the app was not running (delivered at its next
/// start), and even when it was cancelled. It is sent once the job has
/// stopped touching its file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    Finished(BlobId),
    Failed { id: BlobId, reason: String },
}

/// Bytes received so far by each running job.
pub type Progress = HashMap<BlobId, u64>;

/// Where a downloader sends its events. Given when it is made.
pub type EventSender = mpsc::UnboundedSender<Event>;

pub trait Downloader: Send + Sync {
    /// Hand jobs over. Returns once they are accepted (on mobile: recorded
    /// by the system), not when they are done. A job for a file already
    /// being downloaded is ignored: the caller submits a file again only
    /// after the event of its previous job.
    fn submit(&self, jobs: Vec<Job>);

    /// Stop these jobs. Each deletes its file and ends with a `Failed`
    /// event, maybe after this returns.
    fn cancel(&self, ids: &[BlobId]);

    /// The jobs this downloader still runs or will run (after a restart on
    /// desktop: none).
    fn active(&self) -> Vec<BlobId>;

    /// Bytes received by the running jobs, if this platform reports them:
    /// one that shows them itself (a live notification) may not.
    fn progress(&self) -> Option<watch::Receiver<Progress>> {
        None
    }
}

/// The downloader of the platform this is compiled for.
pub fn platform(events: EventSender) -> Arc<dyn Downloader> {
    Arc::new(desktop::DesktopDownloader::new(events))
}
