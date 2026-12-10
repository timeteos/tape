//! Sending files to platform downloaders (ADR 0005, section 5).
//!
//! A device downloads a file with a ticket: it asks a member, over the
//! authenticated connection, for a token covering a list of files (the
//! ticket protocol is `tape-transfer`'s), then fetches each one with
//! `GET /t/<token>/<64 hex digits>`. Platform downloaders (WorkManager,
//! background `URLSession`) do not implement our application authentication,
//! so HTTP/1.1 ticket requests use the token as authorization.
//! Such connections reach this route and nothing else.
//!
//! The network only routes: whether a token is good for a file, and where
//! the file is, is asked of [`Tickets`], given by `tape-transfer`. The file
//! is sent as it is read, never whole in memory.

use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;

use bytes::Bytes;
use http_body_util::Either;
use http_body_util::channel::Channel;
use hyper::header::CONTENT_LENGTH;
use hyper::{Method, Request, Response, StatusCode};
use tape_core::ops::BlobId;
use tokio::io::AsyncReadExt;

use crate::lan::{LanNetwork, ResponseBody, status};

/// Bytes read from disk and sent at a time.
const CHUNK: usize = 256 << 10;
/// A downloader that takes no data for this long is dropped, with its file.
const STALLED: std::time::Duration = std::time::Duration::from_secs(30);

pub type FilesFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// The tickets this device gave out. Implemented by `tape-transfer`.
pub trait Tickets: Send + Sync + 'static {
    /// The file of `blob`, if `token` is a valid ticket for it (not
    /// expired, its requester still trusted) and this device has it.
    fn redeem(&self, token: &str, blob: BlobId) -> FilesFuture<'_, Option<PathBuf>>;
}

impl LanNetwork {
    /// Send files to ticket holders, as `tickets` allows; `None` sends none.
    pub fn serve_tickets(&self, tickets: Option<Arc<dyn Tickets>>) {
        *self
            .inner()
            .tickets
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = tickets;
    }

    /// Stop sending files for `tickets`, if they are still the ones served
    /// (a newer session may have replaced them already).
    pub fn withdraw_tickets(&self, tickets: &Arc<dyn Tickets>) {
        let mut served = self
            .inner()
            .tickets
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if served
            .as_ref()
            .is_some_and(|current| Arc::ptr_eq(current, tickets))
        {
            *served = None;
        }
    }
}

/// The URL path of a file under a ticket: `/t/<token>/<64 hex digits>`.
pub fn ticket_path(token: &str, blob: BlobId) -> String {
    format!("/t/{token}/{blob}")
}

/// Answer a request on an HTTP/1.1 connection: only
/// `GET /t/<token>/<blob>`.
pub(crate) async fn serve<B>(
    tickets: Option<Arc<dyn Tickets>>,
    request: Request<B>,
) -> Response<ResponseBody> {
    if request.method() != Method::GET {
        return status(StatusCode::METHOD_NOT_ALLOWED);
    }
    let Some((token, blob)) = parse_path(request.uri().path()) else {
        return status(StatusCode::NOT_FOUND);
    };
    let Some(tickets) = tickets else {
        log::warn!("ticket {blob}: refused, no library served");
        return status(StatusCode::NOT_FOUND);
    };
    let Some(path) = tickets.redeem(token, blob).await else {
        log::warn!("ticket {blob}: refused");
        return status(StatusCode::NOT_FOUND);
    };
    let Ok(mut file) = tokio::fs::File::open(&path).await else {
        log::warn!("ticket {blob}: cannot open {}", path.display());
        return status(StatusCode::NOT_FOUND);
    };
    let Ok(length) = file.metadata().await.map(|metadata| metadata.len()) else {
        return status(StatusCode::NOT_FOUND);
    };

    let (mut sender, body) = Channel::new(4);
    tokio::spawn(async move {
        let mut buffer = vec![0; CHUNK];
        loop {
            match file.read(&mut buffer).await {
                Ok(0) => return,
                Ok(read) => {
                    let chunk = Bytes::copy_from_slice(&buffer[..read]);
                    match tokio::time::timeout(STALLED, sender.send_data(chunk)).await {
                        Ok(Ok(())) => {}
                        // The downloader went away, or stopped reading.
                        Ok(Err(_)) => return,
                        Err(_) => {
                            log::warn!("ticket {blob}: the downloader stopped reading");
                            sender.abort(std::io::Error::new(
                                std::io::ErrorKind::TimedOut,
                                "the downloader stopped reading",
                            ));
                            return;
                        }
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
    response.headers_mut().insert(CONTENT_LENGTH, length.into());
    response
}

/// `/t/<token>/<64 hex digits>`: the token (letters and digits only) and
/// the blob.
fn parse_path(path: &str) -> Option<(&str, BlobId)> {
    let (token, blob) = path.strip_prefix("/t/")?.split_once('/')?;
    let token_ok = !token.is_empty()
        && token.len() <= 128
        && token.bytes().all(|byte| byte.is_ascii_alphanumeric());
    if !token_ok {
        return None;
    }
    let blob = BlobId::parse_text(&format!("blake3:{blob}")).ok()?;
    Some((token, blob))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ticket_paths_are_parsed_strictly() {
        let blob = BlobId([0xab; 32]);
        let path = ticket_path("t0ken", blob);
        assert_eq!(parse_path(&path), Some(("t0ken", blob)));
        assert_eq!(parse_path("/t/t0ken/abcd"), None);
        assert_eq!(parse_path(&path.replace("t0ken", "../x")), None);
        assert_eq!(parse_path(&path.replace("t0ken", "")), None);
        assert_eq!(parse_path(&format!("{path}/more")), None);
        assert_eq!(parse_path(&path.replace("/t/", "/blob/")), None);
    }
}
