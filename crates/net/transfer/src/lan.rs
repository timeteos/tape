//! The desktop [`Fetcher`]: the Rust client of the real network, while the
//! app runs. Mobile will bring its own (the system's background
//! downloader).

use std::path::Path;
use std::sync::Arc;

use tape_core::ops::BlobId;
use tape_network::PeerId;
use tape_network::files::DownloadError;
use tape_network::lan::LanNetwork;

use crate::{FetchError, Fetched, Fetcher, TransferFuture};

pub struct LanFetcher(pub Arc<LanNetwork>);

impl Fetcher for LanFetcher {
    fn fetch<'a>(
        &'a self,
        peer: &'a PeerId,
        blob: BlobId,
        partial: &'a Path,
    ) -> TransferFuture<'a, Result<Fetched, FetchError>> {
        Box::pin(async move {
            match self.0.download(peer, blob, partial).await {
                Ok(downloaded) => Ok(Fetched {
                    extension: downloaded.extension,
                }),
                Err(DownloadError::NotFound) => Err(FetchError::NotThere),
                Err(DownloadError::Network(_)) => Err(FetchError::Unreachable),
                Err(DownloadError::File(message)) => Err(FetchError::Failed(message)),
            }
        })
    }
}
