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

fn outcome(id: BlobId, success: bool, reason: &str, kind: DownloadFailureKind) -> DownloadOutcome {
    DownloadOutcome {
        id: id.to_text(),
        success,
        reason: reason.into(),
        kind,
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
        silent: false,
    }]);
    assert_eq!(
        receiver.try_recv().unwrap(),
        Event::Failed {
            id,
            failure: Failure::Local("host threw".into())
        }
    );
    assert_eq!(adapter.active(), None);
    adapter.cancel(&[id]);
    assert_eq!(
        receiver.try_recv().unwrap(),
        Event::Failed {
            id,
            failure: Failure::Cancelled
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
        outcome(id, true, "", DownloadFailureKind::Peer).event(),
        Ok(Event::Finished(id))
    );
    assert!(
        DownloadOutcome {
            id: "bad".into(),
            ..outcome(id, true, "", DownloadFailureKind::Peer)
        }
        .event()
        .is_err()
    );
}

#[test]
fn failure_kinds_become_typed_failures() {
    let id = BlobId([1; 32]);
    let failure = |kind| match outcome(id, false, "why", kind).event() {
        Ok(Event::Failed { failure, .. }) => failure,
        other => panic!("{other:?}"),
    };
    assert_eq!(
        failure(DownloadFailureKind::Peer),
        Failure::Peer("why".into())
    );
    assert_eq!(
        failure(DownloadFailureKind::Local),
        Failure::Local("why".into())
    );
    assert_eq!(failure(DownloadFailureKind::NoSpace), Failure::NoSpace);
    assert_eq!(failure(DownloadFailureKind::Cancelled), Failure::Cancelled);
}

#[test]
fn host_progress_feeds_the_watch_until_the_outcome() {
    let (sender, _receiver) = tokio::sync::mpsc::unbounded_channel();
    let adapter = NativeDownloader { token: -2 };
    receivers().insert(
        adapter.token,
        Receivers {
            events: sender,
            progress: watch::Sender::new(Progress::new()),
        },
    );
    let progress = adapter.progress().unwrap();
    let id = BlobId([4; 32]);
    downloader_progress(adapter.token, id.to_text(), 1_000);
    assert_eq!(progress.borrow().get(&id), Some(&1_000));
    // Unknown tokens and ids are ignored.
    downloader_progress(-3, id.to_text(), 5);
    downloader_progress(adapter.token, "bad".into(), 5);
    assert_eq!(progress.borrow().len(), 1);
    assert!(downloader_event(
        adapter.token,
        outcome(id, true, "", DownloadFailureKind::Peer)
    ));
    assert!(progress.borrow().is_empty());
    receivers().remove(&adapter.token);
    // This manually constructed adapter has no host to detach.
    std::mem::forget(adapter);
}

#[test]
fn wholesale_failures_cover_every_job_and_id() {
    let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel();
    let adapter = NativeDownloader { token: -1 };
    receivers().insert(
        adapter.token,
        Receivers {
            events: sender,
            progress: watch::Sender::new(Progress::new()),
        },
    );
    for id in [BlobId([1; 32]), BlobId([2; 32])] {
        adapter.failed(id, Failure::Local("host missing".into()));
        assert_eq!(
            receiver.try_recv().unwrap(),
            Event::Failed {
                id,
                failure: Failure::Local("host missing".into())
            }
        );
    }
    adapter.failed(BlobId([1; 32]), Failure::Cancelled);
    assert_eq!(
        receiver.try_recv().unwrap(),
        Event::Failed {
            id: BlobId([1; 32]),
            failure: Failure::Cancelled
        }
    );
    receivers().remove(&adapter.token);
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
        silent: true,
    };
    let record = DownloadJob::from(&job);
    assert_eq!(record.id, job.id.to_text());
    assert_eq!(record.url, job.url);
    assert_eq!(record.destination, job.destination.to_str().unwrap());
    assert_eq!(record.size, job.size);
    assert!(record.silent);
}
