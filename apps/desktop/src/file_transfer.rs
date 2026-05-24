use tape_app::{
    AppResult, FileTransferEvent, FileTransferEventStream, FileTransferFuture, FileTransferId,
    FileTransferRequest, FileTransferService, FileTransferSnapshot,
};
use tokio::sync::broadcast;

pub(crate) struct DesktopFileTransferService {
    events: broadcast::Sender<FileTransferEvent>,
}

impl DesktopFileTransferService {
    pub(crate) fn new() -> Self {
        let (events, _) = broadcast::channel(256);
        Self { events }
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
        let _ = request;
        Box::pin(async move { todo!() })
    }

    fn cancel<'a>(&'a self, id: FileTransferId) -> FileTransferFuture<'a, AppResult<()>> {
        let _ = id;
        Box::pin(async move { todo!() })
    }

    fn snapshot<'a>(&'a self) -> FileTransferFuture<'a, AppResult<Vec<FileTransferSnapshot>>> {
        Box::pin(async move { todo!() })
    }
}
