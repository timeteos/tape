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
//! - Android: WorkManager jobs reached over UniFFI, persisted across restarts;
//! - iOS: a background `URLSession` host with persisted jobs and outcomes.
//!
//! A downloader carries bytes and nothing else: it does not check files,
//! pick peers or retry (`tape-transfer` does). A failed or cancelled job
//! deletes what it wrote.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use tape_core::ops::BlobId;
use tokio::sync::{mpsc, watch};

#[cfg(feature = "uniffi")]
pub mod mobile;
#[cfg(feature = "uniffi")]
uniffi::setup_scaffolding!();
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
    /// Silent background transfer (covers): no OS progress notification,
    /// foreground service notice, or Live Activity.
    pub silent: bool,
}

/// How a job ended. Each accepted job has one outcome, even when cancelled
/// or completed while the app was absent (delivered on the next start).
/// Android can replay an outcome after a crash during delivery; the app
/// settles by the file. Events are sent only after file IO has stopped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    Finished(BlobId),
    Failed { id: BlobId, failure: Failure },
}

/// Why a job failed, by whose side failed: `tape-transfer` asks another
/// device only when the peer's side did (ADR 0005, section 4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    /// Stopped by `cancel` (or by the system, on mobile).
    Cancelled,
    /// The peer's side: unreachable, timeout, HTTP status, wrong size, TLS.
    Peer(String),
    /// This device's side: cannot create or write the file.
    Local(String),
    /// This device's disk is full.
    NoSpace,
}

/// Bytes received so far by each running job.
pub type Progress = HashMap<BlobId, u64>;

/// Where a downloader sends its events. Given when it is made.
pub type EventSender = mpsc::UnboundedSender<Event>;

pub trait Downloader: Send + Sync {
    /// Hand jobs over without waiting for completion. Returns once the
    /// platform has recorded every job it accepted (on Android, once
    /// WorkManager has recorded each job); a job the platform could not
    /// record ends with a `Failed` event instead. Never blocks the main
    /// thread. A job for a file already being downloaded is ignored:
    /// submit again only after the event of its previous job.
    fn submit(&self, jobs: Vec<Job>);

    /// Stop these jobs. Each deletes its file and ends with a `Failed`
    /// event (on Android, before this returns and after file IO has stopped).
    fn cancel(&self, ids: &[BlobId]);

    /// The jobs this downloader still runs or will run (after a restart on
    /// desktop: none). `None` means unknown (the platform could not be
    /// asked): callers must not settle anything from it.
    fn active(&self) -> Option<Vec<BlobId>>;

    /// Bytes received by the running jobs, a few times a second at most.
    /// Lossy: a watch of the latest counts. `None` if this platform does not
    /// report them.
    fn progress(&self) -> Option<watch::Receiver<Progress>> {
        None
    }
}

/// The platform downloader. Android retains its foreground fallback if its
/// host cannot attach. iOS reports failed jobs instead: it must not silently
/// replace background transfers with foreground downloads. Must be called
/// within a Tokio runtime, which the desktop implementation needs.
pub fn platform(events: EventSender) -> Arc<dyn Downloader> {
    #[cfg(all(any(target_os = "android", target_os = "ios"), feature = "uniffi"))]
    {
        match mobile::NativeDownloader::new(events.clone()) {
            Ok(downloader) => Arc::new(downloader),
            Err(error) => {
                #[cfg(target_os = "ios")]
                {
                    log::warn!("iOS downloader unavailable: {error}");
                    Arc::new(UnavailableDownloader {
                        events,
                        reason: error,
                    })
                }
                #[cfg(not(target_os = "ios"))]
                {
                    log::warn!(
                        "Mobile downloader unavailable ({error}); \
                     using the foreground desktop downloader"
                    );
                    Arc::new(desktop::DesktopDownloader::new(events))
                }
            }
        }
    }
    #[cfg(not(all(any(target_os = "android", target_os = "ios"), feature = "uniffi")))]
    {
        Arc::new(desktop::DesktopDownloader::new(events))
    }
}

#[cfg(all(target_os = "ios", feature = "uniffi"))]
struct UnavailableDownloader {
    events: EventSender,
    reason: String,
}

#[cfg(all(target_os = "ios", feature = "uniffi"))]
impl Downloader for UnavailableDownloader {
    fn submit(&self, jobs: Vec<Job>) {
        for job in jobs {
            let _ = self.events.send(Event::Failed {
                id: job.id,
                failure: Failure::Local(format!(
                    "iOS background downloader unavailable: {}",
                    self.reason
                )),
            });
        }
    }

    fn cancel(&self, ids: &[BlobId]) {
        for id in ids {
            let _ = self.events.send(Event::Failed {
                id: *id,
                failure: Failure::Cancelled,
            });
        }
    }

    fn active(&self) -> Option<Vec<BlobId>> {
        None
    }
}
