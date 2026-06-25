use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine;
use tape_app::{
    AppError, AppResult, FileTransferEvent, FileTransferFuture, FileTransferId,
    FileTransferRequests, FileTransferService, FileTransferSource, FileTransferState,
    TransferWatch,
};
use tape_replication::{FetchBlob, ReplicationTransport, TcpJsonTransport};
use tokio::sync::watch;
use tokio::task::AbortHandle;

pub(crate) struct DesktopFileTransferService {
    transfers: Arc<Mutex<BTreeMap<FileTransferId, DesktopTransfer>>>,
}

struct DesktopTransfer {
    events: watch::Sender<FileTransferEvent>,
    task: Option<AbortHandle>,
}

impl DesktopFileTransferService {
    pub(crate) fn new() -> Self {
        Self {
            transfers: Arc::new(Mutex::new(BTreeMap::new())),
        }
    }
}

impl FileTransferService for DesktopFileTransferService {
    fn subscribe<'a>(
        &'a self,
        transfer_id: &'a FileTransferId,
    ) -> FileTransferFuture<'a, AppResult<TransferWatch>> {
        Box::pin(async move {
            self.transfers
                .lock()
                .map_err(|_| AppError::new("desktop file transfers are unavailable"))?
                .get(transfer_id)
                .map(|transfer| transfer.events.subscribe())
                .ok_or_else(|| {
                    AppError::new(format!("file transfer {} does not exist", transfer_id.0))
                })
        })
    }

    fn enqueue<'a>(
        &'a self,
        requests: FileTransferRequests,
    ) -> FileTransferFuture<'a, AppResult<()>> {
        Box::pin(async move {
            let transfer_id = requests.transfer_id.clone();
            let initial_event = FileTransferEvent {
                state: FileTransferState::Pending,
                transfer_id: transfer_id.clone(),
                source: requests
                    .file_requests
                    .first()
                    .map(|request| request.source.clone()),
                last_error: None,
            };
            let (events, _) = watch::channel(initial_event);
            {
                let mut transfers = self
                    .transfers
                    .lock()
                    .map_err(|_| AppError::new("desktop file transfers are unavailable"))?;
                if transfers.contains_key(&transfer_id) {
                    return Err(AppError::new(format!(
                        "file transfer {} already exists",
                        transfer_id.0
                    )));
                }
                transfers.insert(
                    transfer_id.clone(),
                    DesktopTransfer {
                        events: events.clone(),
                        task: None,
                    },
                );
            }

            let task = tokio::spawn(run_transfer(requests, events));
            if let Ok(mut transfers) = self.transfers.lock() {
                if let Some(transfer) = transfers.get_mut(&transfer_id) {
                    transfer.task = Some(task.abort_handle());
                }
            }
            Ok(())
        })
    }

    fn cancel<'a>(&'a self, transfer_id: FileTransferId) -> FileTransferFuture<'a, AppResult<()>> {
        Box::pin(async move {
            let mut transfers = self
                .transfers
                .lock()
                .map_err(|_| AppError::new("desktop file transfers are unavailable"))?;
            let transfer = transfers.get_mut(&transfer_id).ok_or_else(|| {
                AppError::new(format!("file transfer {} does not exist", transfer_id.0))
            })?;
            if let Some(task) = transfer.task.take() {
                task.abort();
            }
            transfer.events.send_replace(FileTransferEvent {
                state: FileTransferState::Cancelled,
                transfer_id,
                source: transfer.events.borrow().source.clone(),
                last_error: None,
            });
            Ok(())
        })
    }

    fn reconcile<'a>(&'a self) -> FileTransferFuture<'a, AppResult<()>> {
        Box::pin(async move { Ok(()) })
    }
}

async fn run_transfer(requests: FileTransferRequests, events: watch::Sender<FileTransferEvent>) {
    let transfer_id = requests.transfer_id.clone();
    let total_bytes = requests.total_size_bytes;
    let result = run_transfer_inner(&requests, &events, total_bytes).await;
    if matches!(events.borrow().state, FileTransferState::Cancelled) {
        return;
    }

    match result {
        Ok(()) => publish(
            &events,
            &transfer_id,
            None,
            FileTransferState::Completed,
            None,
        ),
        Err(error) => publish(
            &events,
            &transfer_id,
            events.borrow().source.clone(),
            FileTransferState::Failed,
            Some(error.message),
        ),
    }
}

async fn run_transfer_inner(
    requests: &FileTransferRequests,
    events: &watch::Sender<FileTransferEvent>,
    declared_total_bytes: u64,
) -> AppResult<()> {
    if requests.file_requests.is_empty() {
        return Ok(());
    }

    let mut transport = connect(requests, events).await;
    publish(
        events,
        &requests.transfer_id,
        requests
            .file_requests
            .first()
            .map(|request| request.source.clone()),
        FileTransferState::Running {
            received_bytes: 0,
            total_bytes: declared_total_bytes,
        },
        None,
    );
    let mut completed_bytes = 0_u64;

    for request in &requests.file_requests {
        match &request.source {
            FileTransferSource::Database => {
                let events = events.clone();
                let transfer_id = requests.transfer_id.clone();
                let source = request.source.clone();
                let before = completed_bytes;
                let total = declared_total_bytes;
                let received = transport
                    .fetch_database(
                        &request.output_path,
                        request.size_bytes,
                        move |received, remote_total| {
                            publish(
                                &events,
                                &transfer_id,
                                Some(source.clone()),
                                FileTransferState::Running {
                                    received_bytes: before.saturating_add(received),
                                    total_bytes: total.max(before.saturating_add(remote_total)),
                                },
                                None,
                            );
                        },
                    )
                    .await
                    .map_err(replication_error)?;
                verify_expected_size(request.size_bytes, received, &request.output_path)?;
                completed_bytes = completed_bytes.saturating_add(received);
            }
            FileTransferSource::Blob(blob_id) => {
                let payload = transport
                    .fetch_blob(FetchBlob {
                        blob_id: blob_id.clone(),
                        size_bytes: request.size_bytes,
                    })
                    .await
                    .map_err(replication_error)?;
                if payload.blob_id != *blob_id {
                    return Err(AppError::new(format!(
                        "peer returned blob {}, expected {}",
                        payload.blob_id.0, blob_id.0
                    )));
                }
                verify_expected_size(request.size_bytes, payload.size_bytes, &request.output_path)?;
                let bytes = base64::engine::general_purpose::STANDARD
                    .decode(payload.base64_data.as_bytes())
                    .map_err(|error| AppError::new(format!("failed to decode blob: {error}")))?;
                verify_blob(blob_id, payload.size_bytes, &bytes)?;
                write_file_atomically(&request.output_path, &bytes).await?;
                completed_bytes = completed_bytes.saturating_add(payload.size_bytes);
            }
        }

        publish(
            events,
            &requests.transfer_id,
            Some(request.source.clone()),
            FileTransferState::Running {
                received_bytes: completed_bytes,
                total_bytes: declared_total_bytes.max(completed_bytes),
            },
            None,
        );
    }
    Ok(())
}

async fn connect(
    requests: &FileTransferRequests,
    events: &watch::Sender<FileTransferEvent>,
) -> TcpJsonTransport {
    let mut retry_delay = Duration::from_secs(1);
    loop {
        match TcpJsonTransport::connect(requests.peer.address.as_str()).await {
            Ok(transport) => return transport,
            Err(error) => {
                publish(
                    events,
                    &requests.transfer_id,
                    requests
                        .file_requests
                        .first()
                        .map(|request| request.source.clone()),
                    FileTransferState::WaitingForConnection,
                    Some(error.message),
                );
                tokio::time::sleep(retry_delay).await;
                retry_delay = (retry_delay * 2).min(Duration::from_secs(30));
            }
        }
    }
}

fn publish(
    events: &watch::Sender<FileTransferEvent>,
    transfer_id: &FileTransferId,
    source: Option<FileTransferSource>,
    state: FileTransferState,
    last_error: Option<String>,
) {
    events.send_replace(FileTransferEvent {
        state,
        transfer_id: transfer_id.clone(),
        source,
        last_error,
    });
}

fn verify_expected_size(expected: u64, actual: u64, path: &Path) -> AppResult<()> {
    if expected != actual {
        return Err(AppError::new(format!(
            "download size mismatch for {}: expected {expected} bytes, got {actual}",
            path.display()
        )));
    }
    Ok(())
}

fn verify_blob(blob_id: &tape_core::BlobId, expected_size: u64, bytes: &[u8]) -> AppResult<()> {
    if bytes.len() as u64 != expected_size {
        return Err(AppError::new(format!(
            "blob {} size mismatch: expected {expected_size} bytes, got {}",
            blob_id.0,
            bytes.len()
        )));
    }
    let expected_hash = blob_id
        .0
        .strip_prefix("blake3:")
        .ok_or_else(|| AppError::new(format!("unsupported blob identifier {}", blob_id.0)))?;
    if blake3::hash(bytes).to_hex().as_str() != expected_hash {
        return Err(AppError::new(format!(
            "blob {} failed integrity verification",
            blob_id.0
        )));
    }
    Ok(())
}

async fn write_file_atomically(path: &Path, bytes: &[u8]) -> AppResult<()> {
    if let Some(parent) = path.parent() {
        tokio::fs::create_dir_all(parent).await.map_err(io_error)?;
    }
    let temporary_path = path.with_extension(format!(
        "{}.part",
        path.extension()
            .and_then(|extension| extension.to_str())
            .unwrap_or("download")
    ));
    tokio::fs::write(&temporary_path, bytes)
        .await
        .map_err(io_error)?;
    tokio::fs::rename(&temporary_path, path)
        .await
        .map_err(io_error)?;
    Ok(())
}

fn replication_error(error: tape_replication::ReplicationError) -> AppError {
    AppError::new(format!("replication error: {}", error.message))
}

fn io_error(error: std::io::Error) -> AppError {
    AppError::new(format!("file transfer I/O error: {error}"))
}
