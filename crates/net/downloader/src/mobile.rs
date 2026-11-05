//! Typed mobile transport. WorkManager or URLSession owns persisted jobs and outcomes.
use crate::{Downloader, Event, EventSender, Job};
use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicI64, Ordering},
    },
};
use tape_core::ops::BlobId;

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
}
impl From<&Job> for DownloadJob {
    fn from(job: &Job) -> Self {
        Self {
            id: job.id.to_text(),
            url: job.url.clone(),
            destination: job.destination.to_string_lossy().into_owned(),
            size: job.size,
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DownloadOutcome {
    pub id: String,
    pub success: bool,
    pub reason: String,
}
impl DownloadOutcome {
    fn event(self) -> Result<Event, String> {
        let id = BlobId::parse_text(&self.id).map_err(|e| e.to_string())?;
        Ok(if self.success {
            Event::Finished(id)
        } else {
            Event::Failed {
                id,
                reason: self.reason,
            }
        })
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
static HOST: OnceLock<Arc<dyn DownloaderHost>> = OnceLock::new();
static EVENTS: OnceLock<Mutex<HashMap<i64, EventSender>>> = OnceLock::new();
static NEXT: AtomicI64 = AtomicI64::new(1);
fn senders() -> std::sync::MutexGuard<'static, HashMap<i64, EventSender>> {
    EVENTS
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
    senders()
        .get(&token)
        .is_some_and(|sender| sender.send(event).is_ok())
}
fn attach(host: &dyn DownloaderHost, events: EventSender) -> Result<i64, String> {
    let token = NEXT.fetch_add(1, Ordering::Relaxed);
    senders().insert(token, events);
    if let Err(error) = host.attach(token) {
        // The host may have installed its receiver before failing: detach
        // it, or it would keep settling WorkManager jobs (and deleting
        // their files) while the desktop fallback downloads.
        let _ = host.detach(token);
        senders().remove(&token);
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
    fn failed(&self, id: BlobId, reason: String) {
        if let Some(sender) = senders().get(&self.token) {
            let _ = sender.send(Event::Failed { id, reason });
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
                    self.failed(job.id, error.to_string());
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
            eprintln!("Mobile downloader cancellation failed: {error}");
            for id in ids {
                self.failed(*id, "cancelled".into());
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
}
impl Drop for NativeDownloader {
    fn drop(&mut self) {
        let _ = HOST.get().expect("installed host").detach(self.token);
        senders().remove(&self.token);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct FailingHost;
    impl DownloaderHost for FailingHost {
        fn attach(&self, _: i64) -> Result<(), HostError> {
            Ok(())
        }
        fn submit(&self, _: i64, _: Vec<DownloadJob>) -> Result<Vec<DownloadOutcome>, HostError> {
            Err(HostError::Failure {
                reason: "host threw".into(),
            })
        }
        fn cancel(&self, _: i64, _: Vec<String>) -> Result<(), HostError> {
            Err(HostError::Failure {
                reason: "host threw".into(),
            })
        }
        fn active(&self, _: i64) -> Result<Option<Vec<String>>, HostError> {
            Err(HostError::Failure {
                reason: "host threw".into(),
            })
        }
        fn detach(&self, _: i64) -> Result<(), HostError> {
            Ok(())
        }
    }

    #[test]
    fn host_failures_settle_submissions_but_leave_active_unknown() {
        install_downloader_host(Arc::new(FailingHost));
        let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel();
        let adapter = NativeDownloader::new(sender).unwrap();
        let id = BlobId([9; 32]);
        adapter.submit(vec![Job {
            id,
            url: "http://peer/blob".into(),
            destination: "/files/blob".into(),
            size: 7,
        }]);
        assert_eq!(
            receiver.try_recv().unwrap(),
            Event::Failed {
                id,
                reason: "host threw".into()
            }
        );
        assert_eq!(adapter.active(), None);
        adapter.cancel(&[id]);
        assert_eq!(
            receiver.try_recv().unwrap(),
            Event::Failed {
                id,
                reason: "cancelled".into()
            }
        );
        drop(adapter);
        assert!(receiver.is_closed());
    }

    /// Installs its receiver, then throws, like a Kotlin host whose
    /// delivery of persisted outcomes fails during attach.
    #[derive(Default)]
    struct AttachThrows {
        detached: Mutex<Vec<i64>>,
    }
    impl DownloaderHost for AttachThrows {
        fn attach(&self, _: i64) -> Result<(), HostError> {
            Err(HostError::Failure {
                reason: "deliver threw".into(),
            })
        }
        fn submit(&self, _: i64, _: Vec<DownloadJob>) -> Result<Vec<DownloadOutcome>, HostError> {
            unreachable!()
        }
        fn cancel(&self, _: i64, _: Vec<String>) -> Result<(), HostError> {
            unreachable!()
        }
        fn active(&self, _: i64) -> Result<Option<Vec<String>>, HostError> {
            unreachable!()
        }
        fn detach(&self, token: i64) -> Result<(), HostError> {
            self.detached.lock().unwrap().push(token);
            Ok(())
        }
    }

    #[test]
    fn failed_attach_detaches_the_host_and_drops_the_sender() {
        let host = AttachThrows::default();
        let (sender, receiver) = tokio::sync::mpsc::unbounded_channel();
        assert_eq!(attach(&host, sender), Err("deliver threw".into()));
        assert_eq!(host.detached.lock().unwrap().len(), 1);
        assert!(receiver.is_closed());
    }

    #[test]
    fn outcome_ids_include_algorithm_and_reject_invalid_ids() {
        let id = BlobId([7; 32]);
        assert_eq!(
            DownloadOutcome {
                id: id.to_text(),
                success: true,
                reason: String::new()
            }
            .event(),
            Ok(Event::Finished(id))
        );
        assert!(
            DownloadOutcome {
                id: "bad".into(),
                success: true,
                reason: String::new()
            }
            .event()
            .is_err()
        );
    }

    #[test]
    fn submit_failures_become_failed_events() {
        let id = BlobId([1; 32]);
        assert_eq!(
            DownloadOutcome {
                id: id.to_text(),
                success: false,
                reason: "no space".into()
            }
            .event(),
            Ok(Event::Failed {
                id,
                reason: "no space".into()
            })
        );
    }

    #[test]
    fn wholesale_failures_cover_every_job_and_id() {
        let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel();
        let adapter = NativeDownloader { token: -1 };
        senders().insert(adapter.token, sender);
        for id in [BlobId([1; 32]), BlobId([2; 32])] {
            adapter.failed(id, "host missing".into());
            assert_eq!(
                receiver.try_recv().unwrap(),
                Event::Failed {
                    id,
                    reason: "host missing".into()
                }
            );
        }
        adapter.failed(BlobId([1; 32]), "cancelled".into());
        assert_eq!(
            receiver.try_recv().unwrap(),
            Event::Failed {
                id: BlobId([1; 32]),
                reason: "cancelled".into()
            }
        );
        senders().remove(&adapter.token);
        // This manually constructed adapter has no host to detach.
        std::mem::forget(adapter);
    }

    #[test]
    fn job_preserves_paths_urls_and_large_sizes() {
        let job = Job {
            id: BlobId([3; 32]),
            url: "https://[::1]:4400/t/ticket/blob".into(),
            destination: "/data/files/a \"song\".flac".into(),
            size: 1_u64 << 40,
        };
        let record = DownloadJob::from(&job);
        assert_eq!(record.id, job.id.to_text());
        assert_eq!(record.url, job.url);
        assert_eq!(record.destination, job.destination.to_str().unwrap());
        assert_eq!(record.size, job.size);
    }
}
