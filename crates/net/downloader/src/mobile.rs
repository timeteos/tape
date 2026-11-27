//! Typed mobile transport. WorkManager or URLSession owns persisted jobs and outcomes.
use crate::{Downloader, Event, EventSender, Failure, Job, Progress};
use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicI64, Ordering},
    },
};
use tape_core::ops::BlobId;
use tokio::sync::watch;

#[derive(Debug, uniffi::Error)]
pub enum HostError {
    Failure { reason: String },
}
impl std::fmt::Display for HostError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Failure { reason } => f.write_str(reason),
        }
    }
}
impl std::error::Error for HostError {}
impl From<uniffi::UnexpectedUniFFICallbackError> for HostError {
    fn from(error: uniffi::UnexpectedUniFFICallbackError) -> Self {
        Self::Failure {
            reason: error.to_string(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DownloadJob {
    pub id: String,
    pub url: String,
    pub destination: String,
    pub size: u64,
    pub silent: bool,
}
impl From<&Job> for DownloadJob {
    fn from(job: &Job) -> Self {
        Self {
            id: job.id.to_text(),
            url: job.url.clone(),
            destination: job.destination.to_string_lossy().into_owned(),
            size: job.size,
            silent: job.silent,
        }
    }
}

/// Whose side a failed job failed on ([`Failure`]); the host classifies its
/// errors. Ignored when the job succeeded.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum DownloadFailureKind {
    /// Unreachable, timeout, HTTP status, wrong size, TLS: another device may
    /// have the file.
    Peer,
    /// The file cannot be created or written on this device.
    Local,
    /// This device's disk is full.
    NoSpace,
    Cancelled,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DownloadOutcome {
    pub id: String,
    pub success: bool,
    pub reason: String,
    pub kind: DownloadFailureKind,
}
impl DownloadOutcome {
    fn event(self) -> Result<Event, String> {
        let id = BlobId::parse_text(&self.id).map_err(|e| e.to_string())?;
        if self.success {
            return Ok(Event::Finished(id));
        }
        let failure = match self.kind {
            DownloadFailureKind::Peer => Failure::Peer(self.reason),
            DownloadFailureKind::Local => Failure::Local(self.reason),
            DownloadFailureKind::NoSpace => Failure::NoSpace,
            DownloadFailureKind::Cancelled => Failure::Cancelled,
        };
        Ok(Event::Failed { id, failure })
    }
}
#[uniffi::export(with_foreign)]
pub trait DownloaderHost: Send + Sync {
    fn attach(&self, token: i64) -> Result<(), HostError>;
    fn submit(&self, token: i64, jobs: Vec<DownloadJob>)
    -> Result<Vec<DownloadOutcome>, HostError>;
    fn cancel(&self, token: i64, ids: Vec<String>) -> Result<(), HostError>;
    fn active(&self, token: i64) -> Result<Option<Vec<String>>, HostError>;
    fn detach(&self, token: i64) -> Result<(), HostError>;
}

/// Where an attached host's outcomes and bytes go.
struct Receivers {
    events: EventSender,
    progress: watch::Sender<Progress>,
}

static HOST: OnceLock<Arc<dyn DownloaderHost>> = OnceLock::new();
static RECEIVERS: OnceLock<Mutex<HashMap<i64, Receivers>>> = OnceLock::new();
static NEXT: AtomicI64 = AtomicI64::new(1);
fn receivers() -> std::sync::MutexGuard<'static, HashMap<i64, Receivers>> {
    RECEIVERS
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}
#[uniffi::export]
pub fn install_downloader_host(host: Arc<dyn DownloaderHost>) {
    let _ = HOST.set(host);
}
#[uniffi::export]
pub fn downloader_event(token: i64, outcome: DownloadOutcome) -> bool {
    let Ok(event) = outcome.event() else {
        return false;
    };
    let receivers = receivers();
    let Some(receiver) = receivers.get(&token) else {
        return false;
    };
    let (Event::Finished(id) | Event::Failed { id, .. }) = &event;
    receiver
        .progress
        .send_if_modified(|progress| progress.remove(id).is_some());
    receiver.events.send(event).is_ok()
}
/// Bytes a running job has received so far. Hosts call it while attached, a
/// few times a second per job at most.
#[uniffi::export]
pub fn downloader_progress(token: i64, id: String, bytes: u64) {
    let Ok(id) = BlobId::parse_text(&id) else {
        return;
    };
    if let Some(receiver) = receivers().get(&token) {
        receiver.progress.send_modify(|progress| {
            progress.insert(id, bytes);
        });
    }
}
fn attach(host: &dyn DownloaderHost, events: EventSender) -> Result<i64, String> {
    let token = NEXT.fetch_add(1, Ordering::Relaxed);
    receivers().insert(
        token,
        Receivers {
            events,
            progress: watch::Sender::new(Progress::new()),
        },
    );
    if let Err(error) = host.attach(token) {
        // The host may have installed its receiver before failing: detach
        // it, or it would keep settling WorkManager jobs (and deleting
        // their files) while the desktop fallback downloads.
        let _ = host.detach(token);
        receivers().remove(&token);
        return Err(error.to_string());
    }
    Ok(token)
}
pub struct NativeDownloader {
    token: i64,
}
impl NativeDownloader {
    pub fn new(events: EventSender) -> Result<Self, String> {
        let host = HOST
            .get()
            .ok_or("Mobile downloader host is not installed")?;
        Ok(Self {
            token: attach(host.as_ref(), events)?,
        })
    }
    fn failed(&self, id: BlobId, failure: Failure) {
        if let Some(receiver) = receivers().get(&self.token) {
            let _ = receiver.events.send(Event::Failed { id, failure });
        }
    }
}
impl Downloader for NativeDownloader {
    fn submit(&self, jobs: Vec<Job>) {
        if jobs.is_empty() {
            return;
        }
        match HOST
            .get()
            .expect("installed host")
            .submit(self.token, jobs.iter().map(Into::into).collect())
        {
            Ok(outcomes) => {
                for outcome in outcomes {
                    downloader_event(self.token, outcome);
                }
            }
            Err(error) => {
                for job in jobs {
                    self.failed(job.id, Failure::Local(error.to_string()));
                }
            }
        }
    }
    fn cancel(&self, ids: &[BlobId]) {
        if let Err(error) = HOST
            .get()
            .expect("installed host")
            .cancel(self.token, ids.iter().map(|id| id.to_text()).collect())
        {
            log::warn!("Mobile downloader cancellation failed: {error}");
            for id in ids {
                self.failed(*id, Failure::Cancelled);
            }
        }
    }
    fn active(&self) -> Option<Vec<BlobId>> {
        HOST.get()?
            .active(self.token)
            .ok()??
            .iter()
            .map(|id| BlobId::parse_text(id).ok())
            .collect()
    }
    fn progress(&self) -> Option<watch::Receiver<Progress>> {
        Some(receivers().get(&self.token)?.progress.subscribe())
    }
}
impl Drop for NativeDownloader {
    fn drop(&mut self) {
        let _ = HOST.get().expect("installed host").detach(self.token);
        receivers().remove(&self.token);
    }
}

#[cfg(test)]
mod tests;
