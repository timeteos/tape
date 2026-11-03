//! Sending files to peers and receiving them (ADR 0005), over the same
//! connections as syncing, and only between trusted devices.
//!
//! - `GET /blob/<64 hex digits>`: the file whose BLAKE3 hash is that id,
//!   sent as it is read. `Range: bytes=<offset>-` resumes an interrupted
//!   download (`206`). The file's extension travels in
//!   [`EXTENSION_HEADER`], so that the receiver stores it under a name
//!   players recognize.
//! - [`LanNetwork::download`] appends to a partial file, resuming where it
//!   stopped. It does not check the content: the caller hashes the
//!   finished file (the same check whoever downloaded it, see
//!   `tape-transfer`).

use std::fmt;
use std::future::Future;
use std::io::SeekFrom;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use http_body_util::channel::Channel;
use http_body_util::{BodyExt, Either, Full};
use hyper::header::{CONTENT_LENGTH, CONTENT_RANGE, HeaderMap, RANGE};
use hyper::{Method, Request, Response, StatusCode};
use tape_core::ops::BlobId;
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};

use crate::lan::{LanNetwork, PORT_HEADER, ResponseBody, status};
use crate::{NetworkError, PeerId};

/// The extension of the file sent (`flac`, `jpg`), without the dot.
pub const EXTENSION_HEADER: &str = "x-tape-extension";

/// Bytes read from disk and sent at a time.
const CHUNK: usize = 256 << 10;

/// A download that receives nothing for this long is dropped. Its partial
/// file stays, to be resumed.
pub const IDLE_TIMEOUT: Duration = Duration::from_secs(30);

pub type FilesFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// The files this device can send. Implemented by the app.
pub trait Files: Send + Sync + 'static {
    /// The file whose content hashes to `blob`, if this device has it.
    fn locate(&self, blob: BlobId) -> FilesFuture<'_, Option<PathBuf>>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Downloaded {
    /// The extension of the peer's file, if it has a sensible one.
    pub extension: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DownloadError {
    /// The peer cannot be reached, or stopped answering.
    Network(NetworkError),
    /// The peer does not have this file.
    NotFound,
    /// Reading or writing the partial file failed, or the peer's answer
    /// did not fit it.
    File(String),
}

impl fmt::Display for DownloadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Network(error) => write!(f, "{error}"),
            Self::NotFound => f.write_str("the device does not have this file"),
            Self::File(message) => write!(f, "{message}"),
        }
    }
}

impl std::error::Error for DownloadError {}

impl LanNetwork {
    /// Send files to peers from `files`; `None` sends none.
    pub fn serve_files(&self, files: Option<Arc<dyn Files>>) {
        *self
            .inner()
            .files
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = files;
    }

    /// Download `blob` from `peer` into `partial`, after what it already
    /// holds.
    pub async fn download(
        &self,
        peer: &PeerId,
        blob: BlobId,
        partial: &Path,
    ) -> Result<Downloaded, DownloadError> {
        let inner = self.inner();
        let offset = match tokio::fs::metadata(partial).await {
            Ok(metadata) => metadata.len(),
            Err(_) => 0,
        };
        let mut request = Request::builder()
            .method(Method::GET)
            .uri(format!("/blob/{blob}"))
            .header(PORT_HEADER, inner.local_addr.port());
        if offset > 0 {
            request = request.header(RANGE, format!("bytes={offset}-"));
        }
        let request = request
            .body(Full::new(Bytes::new()))
            .expect("a valid request");

        let mut sender = inner
            .connection(peer)
            .await
            .map_err(DownloadError::Network)?;
        let timeout = || DownloadError::Network(NetworkError::Timeout(peer.clone()));
        let response =
            match tokio::time::timeout(inner.config.request_timeout, sender.send_request(request))
                .await
            {
                Ok(Ok(response)) => response,
                _ => {
                    inner.drop_connection(peer);
                    return Err(timeout());
                }
            };
        let append = match response.status() {
            StatusCode::OK => false,
            StatusCode::PARTIAL_CONTENT if range_start(response.headers()) == Some(offset) => true,
            StatusCode::NOT_FOUND => return Err(DownloadError::NotFound),
            StatusCode::FORBIDDEN => {
                inner.drop_connection(peer);
                return Err(DownloadError::Network(NetworkError::Unreachable(
                    peer.clone(),
                )));
            }
            StatusCode::RANGE_NOT_SATISFIABLE => {
                // The partial file is as long as the peer's or longer: it
                // is not a prefix of it. Start over next time.
                remove(partial).await;
                return Err(DownloadError::File(
                    "the partial file is longer than the peer's".to_owned(),
                ));
            }
            other => {
                return Err(DownloadError::File(format!("unexpected answer {other}")));
            }
        };
        let extension = response
            .headers()
            .get(EXTENSION_HEADER)
            .and_then(|value| value.to_str().ok())
            .and_then(sanitize_extension);
        let expected = response
            .headers()
            .get(CONTENT_LENGTH)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.parse::<u64>().ok());

        let file_error = |error: std::io::Error| DownloadError::File(error.to_string());
        let mut file = tokio::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .append(append)
            .truncate(!append)
            .open(partial)
            .await
            .map_err(file_error)?;
        let mut body = response.into_body();
        let mut received = 0u64;
        loop {
            let frame = match tokio::time::timeout(IDLE_TIMEOUT, body.frame()).await {
                Err(_) | Ok(Some(Err(_))) => {
                    // Keep what arrived, to resume from it.
                    let _ = file.flush().await;
                    inner.drop_connection(peer);
                    return Err(timeout());
                }
                Ok(None) => break,
                Ok(Some(Ok(frame))) => frame,
            };
            if let Ok(data) = frame.into_data() {
                file.write_all(&data).await.map_err(file_error)?;
                received += data.len() as u64;
            }
        }
        file.flush().await.map_err(file_error)?;
        if expected.is_some_and(|expected| expected != received) {
            return Err(timeout());
        }
        Ok(Downloaded { extension })
    }
}

/// Answer `GET /blob/<id>` from a trusted peer.
pub(crate) async fn serve(
    files: Option<Arc<dyn Files>>,
    blob: &str,
    headers: &HeaderMap,
) -> Response<ResponseBody> {
    let Ok(blob) = BlobId::parse_text(&format!("blake3:{blob}")) else {
        return status(StatusCode::BAD_REQUEST);
    };
    let Some(files) = files else {
        return status(StatusCode::NOT_FOUND);
    };
    let Some(path) = files.locate(blob).await else {
        return status(StatusCode::NOT_FOUND);
    };
    let Ok(mut file) = tokio::fs::File::open(&path).await else {
        return status(StatusCode::NOT_FOUND);
    };
    let Ok(length) = file.metadata().await.map(|metadata| metadata.len()) else {
        return status(StatusCode::NOT_FOUND);
    };
    let start = match headers.get(RANGE).map(parse_range) {
        None => 0,
        Some(Some(start)) if start < length => start,
        Some(_) => {
            let mut response = status(StatusCode::RANGE_NOT_SATISFIABLE);
            if let Ok(value) = format!("bytes */{length}").parse() {
                response.headers_mut().insert(CONTENT_RANGE, value);
            }
            return response;
        }
    };
    if start > 0 && file.seek(SeekFrom::Start(start)).await.is_err() {
        return status(StatusCode::NOT_FOUND);
    }

    let (mut sender, body) = Channel::new(4);
    tokio::spawn(async move {
        let mut buffer = vec![0; CHUNK];
        loop {
            match file.read(&mut buffer).await {
                Ok(0) => return,
                Ok(read) => {
                    let chunk = Bytes::copy_from_slice(&buffer[..read]);
                    if sender.send_data(chunk).await.is_err() {
                        // The peer went away.
                        return;
                    }
                }
                Err(error) => {
                    sender.abort(error);
                    return;
                }
            }
        }
    });
    let mut response = Response::new(Either::Right(body));
    let headers = response.headers_mut();
    headers.insert(CONTENT_LENGTH, (length - start).into());
    if start > 0 {
        *response.status_mut() = StatusCode::PARTIAL_CONTENT;
        if let Ok(value) = format!("bytes {start}-{}/{length}", length - 1).parse() {
            response.headers_mut().insert(CONTENT_RANGE, value);
        }
    }
    if let Some(extension) = path
        .extension()
        .and_then(|extension| extension.to_str())
        .and_then(sanitize_extension)
        && let Ok(value) = extension.parse()
    {
        response.headers_mut().insert(EXTENSION_HEADER, value);
    }
    response
}

/// `bytes=<start>-`: the only form downloads use.
fn parse_range(value: &hyper::header::HeaderValue) -> Option<u64> {
    value
        .to_str()
        .ok()?
        .strip_prefix("bytes=")?
        .strip_suffix('-')?
        .parse()
        .ok()
}

/// The start of `Content-Range: bytes <start>-<end>/<length>`.
fn range_start(headers: &HeaderMap) -> Option<u64> {
    headers
        .get(CONTENT_RANGE)?
        .to_str()
        .ok()?
        .strip_prefix("bytes ")?
        .split('-')
        .next()?
        .parse()
        .ok()
}

/// A short alphanumeric extension, lowercased; anything else is dropped
/// (it becomes part of a file name).
fn sanitize_extension(extension: &str) -> Option<String> {
    let valid = !extension.is_empty()
        && extension.len() <= 8
        && extension.chars().all(|c| c.is_ascii_alphanumeric());
    valid.then(|| extension.to_ascii_lowercase())
}

async fn remove(path: &Path) {
    let _ = tokio::fs::remove_file(path).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges_and_extensions_are_parsed_strictly() {
        let value = |text: &str| hyper::header::HeaderValue::from_str(text).unwrap();
        assert_eq!(parse_range(&value("bytes=120-")), Some(120));
        assert_eq!(parse_range(&value("bytes=0-99")), None);
        assert_eq!(parse_range(&value("bytes=-5")), None);
        assert_eq!(parse_range(&value("items=1-")), None);
        assert_eq!(sanitize_extension("FLAC"), Some("flac".to_owned()));
        assert_eq!(sanitize_extension("../x"), None);
        assert_eq!(sanitize_extension(""), None);
        assert_eq!(sanitize_extension("verylongext"), None);
    }
}
