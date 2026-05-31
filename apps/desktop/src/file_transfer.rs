use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use tape_app::{
    AppError, AppResult, FileTransferEvent, FileTransferEventStream, FileTransferFuture,
    FileTransferId, FileTransferKind, FileTransferPayload, FileTransferRequest,
    FileTransferService, FileTransferSnapshot, FileTransferState,
};
use tokio::sync::broadcast;

pub(crate) struct DesktopFileTransferService {
    events: broadcast::Sender<FileTransferEvent>,
    snapshots: Arc<Mutex<Vec<FileTransferSnapshot>>>,
    next_id: AtomicU64,
}

impl DesktopFileTransferService {
    pub(crate) fn new() -> Self {
        let (events, _) = broadcast::channel(256);
        Self {
            events,
            snapshots: Arc::new(Mutex::new(Vec::new())),
            next_id: AtomicU64::new(1),
        }
    }
}

impl FileTransferService for DesktopFileTransferService {
    fn subscribe(&self) -> FileTransferEventStream {
        self.events.subscribe()
    }

    fn enqueue<'a>(
        &'a self,
        request: FileTransferRequest,
    ) -> FileTransferFuture<'a, AppResult<FileTransferId>> {
        Box::pin(async move {
            if request.kind != FileTransferKind::InitialDatabase
                || request.payload != FileTransferPayload::FetchDatabase
            {
                return Err(AppError::new(
                    "desktop file transfer only supports initial database downloads",
                ));
            }

            let id = FileTransferId(format!(
                "desktop-transfer-{}",
                self.next_id.fetch_add(1, Ordering::Relaxed)
            ));
            let snapshot = FileTransferSnapshot {
                id: id.clone(),
                kind: request.kind,
                peer_id: request.peer.peer_id.clone(),
                state: FileTransferState::Pending,
                received_bytes: Some(0),
                total_bytes: None,
                output_path: Some(request.output_path.clone()),
                last_error: None,
            };
            upsert_snapshot(&self.snapshots, snapshot.clone());
            let _ = self.events.send(FileTransferEvent::Changed(snapshot));

            let events = self.events.clone();
            let snapshots = self.snapshots.clone();
            let id_for_task = id.clone();
            tokio::spawn(async move {
                run_initial_database_transfer(id_for_task, request, events, snapshots).await;
            });

            Ok(id)
        })
    }

    fn cancel<'a>(&'a self, id: FileTransferId) -> FileTransferFuture<'a, AppResult<()>> {
        Box::pin(async move {
            let mut snapshots = self
                .snapshots
                .lock()
                .map_err(|_| AppError::new("file transfer snapshots are unavailable"))?;
            if let Some(snapshot) = snapshots.iter_mut().find(|snapshot| snapshot.id == id) {
                snapshot.state = FileTransferState::Cancelled;
                let _ = self
                    .events
                    .send(FileTransferEvent::Changed(snapshot.clone()));
            }
            Ok(())
        })
    }

    fn snapshot<'a>(&'a self) -> FileTransferFuture<'a, AppResult<Vec<FileTransferSnapshot>>> {
        Box::pin(async move {
            self.snapshots
                .lock()
                .map(|snapshots| snapshots.clone())
                .map_err(|_| AppError::new("file transfer snapshots are unavailable"))
        })
    }
}

async fn run_initial_database_transfer(
    id: FileTransferId,
    request: FileTransferRequest,
    events: broadcast::Sender<FileTransferEvent>,
    snapshots: Arc<Mutex<Vec<FileTransferSnapshot>>>,
) {
    publish_state(
        &snapshots,
        &events,
        &id,
        FileTransferState::Running,
        None,
        Some(0),
        None,
    );

    let result = async {
        eprintln!(
            "[tape-desktop] initial database transfer connecting peer={} address={} output={}",
            request.peer.peer_id.0,
            request.peer.address,
            request.output_path.display()
        );
        let mut transport = tape_replication::TcpJsonTransport::connect(request.peer.address)
            .await
            .map_err(|error| AppError::new(format!("replication error: {}", error.message)))?;
        let events_for_progress = events.clone();
        let snapshots_for_progress = snapshots.clone();
        let id_for_progress = id.clone();
        transport
            .fetch_database(&request.output_path, move |received, total| {
                publish_progress(
                    &snapshots_for_progress,
                    &events_for_progress,
                    &id_for_progress,
                    received,
                    total,
                );
            })
            .await
            .map_err(|error| AppError::new(format!("replication error: {}", error.message)))
    }
    .await;

    match result {
        Ok(size_bytes) => {
            eprintln!(
                "[tape-desktop] initial database transfer completed id={} bytes={}",
                id.0, size_bytes
            );
            publish_state(
                &snapshots,
                &events,
                &id,
                FileTransferState::Completed,
                None,
                Some(size_bytes),
                Some(size_bytes),
            );
        }
        Err(error) => {
            eprintln!(
                "[tape-desktop] initial database transfer failed id={} error={}",
                id.0, error.message
            );
            publish_state(
                &snapshots,
                &events,
                &id,
                FileTransferState::Failed,
                Some(error.message),
                None,
                None,
            );
        }
    }
}

fn publish_progress(
    snapshots: &Arc<Mutex<Vec<FileTransferSnapshot>>>,
    events: &broadcast::Sender<FileTransferEvent>,
    id: &FileTransferId,
    received_bytes: u64,
    total_bytes: u64,
) {
    if let Ok(mut snapshots) = snapshots.lock() {
        if let Some(snapshot) = snapshots.iter_mut().find(|snapshot| snapshot.id == *id) {
            snapshot.received_bytes = Some(received_bytes);
            snapshot.total_bytes = Some(total_bytes);
        }
    }
    let _ = events.send(FileTransferEvent::Progress {
        id: id.clone(),
        received_bytes,
        total_bytes: Some(total_bytes),
    });
}

fn publish_state(
    snapshots: &Arc<Mutex<Vec<FileTransferSnapshot>>>,
    events: &broadcast::Sender<FileTransferEvent>,
    id: &FileTransferId,
    state: FileTransferState,
    last_error: Option<String>,
    received_bytes: Option<u64>,
    total_bytes: Option<u64>,
) {
    let snapshot = {
        let mut snapshots = match snapshots.lock() {
            Ok(snapshots) => snapshots,
            Err(_) => return,
        };
        let Some(snapshot) = snapshots.iter_mut().find(|snapshot| snapshot.id == *id) else {
            return;
        };
        snapshot.state = state;
        snapshot.last_error = last_error;
        if received_bytes.is_some() {
            snapshot.received_bytes = received_bytes;
        }
        if total_bytes.is_some() {
            snapshot.total_bytes = total_bytes;
        }
        snapshot.clone()
    };
    let _ = events.send(FileTransferEvent::Changed(snapshot));
}

fn upsert_snapshot(
    snapshots: &Arc<Mutex<Vec<FileTransferSnapshot>>>,
    snapshot: FileTransferSnapshot,
) {
    let Ok(mut snapshots) = snapshots.lock() else {
        return;
    };
    if let Some(existing) = snapshots
        .iter_mut()
        .find(|existing| existing.id == snapshot.id)
    {
        *existing = snapshot;
    } else {
        snapshots.push(snapshot);
    }
}
