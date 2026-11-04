//! `tape.tickets/1` (ADR 0005, section 5): a member asks another for a
//! ticket for a list of files, over the authenticated connection; the
//! answer is a token and, for each file the other has, its extension. The
//! files are then downloaded with `GET /t/<token>/<blob>`, which needs no
//! client certificate: what platform downloaders can do.
//!
//! - A ticket covers the files of one library, those the asking member's
//!   library uses: device storage is shared by all the libraries of a
//!   device, a ticket must not open the others.
//! - It lives [`TICKET_LIFETIME`], in memory only: a restart voids it.
//! - It is checked at every download, not only when it was made: its
//!   requester must still be a member, and the file still here.

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use tape_core::ops::BlobId;
use tape_core::ops::wire::{Decoder, EncodeError, Encoder};
use tape_network::{Network, PeerId, Protocol};
use tokio::task::JoinHandle;

use crate::{Shelf, sanitize_extension};

/// Protocol identifier. Bump the version on any incompatible change.
pub const PROTOCOL: Protocol = Protocol("tape.tickets/1");
/// Files a ticket covers at most: a library is asked in several.
pub const MAX_BLOBS: usize = 1_000;
/// How long a ticket stays good: long enough for a mobile system to get
/// to its jobs.
pub const TICKET_LIFETIME: Duration = Duration::from_secs(6 * 3600);
/// Tickets kept at most; the oldest go first.
const MAX_TICKETS: usize = 1_024;

/// "May I download these files of this library?"
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub library: String,
    pub blobs: Vec<BlobId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Response {
    /// A ticket for the files listed: those the device has. Each with the
    /// extension of its file, if it has a sensible one.
    Granted {
        token: String,
        files: Vec<(BlobId, Option<String>)>,
    },
    /// The device does not serve that library (another one is open).
    WrongLibrary,
    BadRequest(String),
}

/// A ticket, as the asking device gets it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ticket {
    pub token: String,
    pub files: Vec<(BlobId, Option<String>)>,
}

impl Request {
    pub fn encode(&self) -> Result<Vec<u8>, EncodeError> {
        let mut out = Encoder::default();
        out.text(&self.library)?;
        out.u32(self.blobs.len() as u32);
        for blob in &self.blobs {
            out.bytes(&blob.0);
        }
        Ok(out.finish())
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, String> {
        let mut input = Decoder::new(bytes);
        let library = input.text().map_err(text)?;
        let count = count(&mut input)?;
        let mut blobs = Vec::with_capacity(count);
        for _ in 0..count {
            blobs.push(blob(&mut input)?);
        }
        input.finish().map_err(text)?;
        Ok(Self { library, blobs })
    }
}

impl Response {
    pub fn encode(&self) -> Result<Vec<u8>, EncodeError> {
        let mut out = Encoder::default();
        match self {
            Self::Granted { token, files } => {
                out.u8(0);
                out.text(token)?;
                out.u32(files.len() as u32);
                for (blob, extension) in files {
                    out.bytes(&blob.0);
                    out.text(extension.as_deref().unwrap_or(""))?;
                }
            }
            Self::WrongLibrary => out.u8(1),
            Self::BadRequest(reason) => {
                out.u8(2);
                out.text(reason)?;
            }
        }
        Ok(out.finish())
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, String> {
        let mut input = Decoder::new(bytes);
        let response = match input.u8().map_err(text)? {
            0 => {
                let token = input.text().map_err(text)?;
                let count = count(&mut input)?;
                let mut files = Vec::with_capacity(count);
                for _ in 0..count {
                    let blob = blob(&mut input)?;
                    let extension = input.text().map_err(text)?;
                    files.push((blob, sanitize_extension(&extension)));
                }
                Self::Granted { token, files }
            }
            1 => Self::WrongLibrary,
            2 => Self::BadRequest(input.text().map_err(text)?),
            other => return Err(format!("unknown response {other}")),
        };
        input.finish().map_err(text)?;
        Ok(response)
    }
}

fn text(error: impl std::fmt::Display) -> String {
    error.to_string()
}

fn count(input: &mut Decoder<'_>) -> Result<usize, String> {
    let count = input.u32().map_err(text)? as usize;
    if count > MAX_BLOBS {
        return Err(format!("{count} files in one ticket"));
    }
    Ok(count)
}

fn blob(input: &mut Decoder<'_>) -> Result<BlobId, String> {
    let bytes = input.bytes().map_err(text)?;
    <[u8; 32]>::try_from(bytes)
        .map(BlobId)
        .map_err(|_| "a blob id is 32 bytes".to_owned())
}

/// Ask `peer` for a ticket for `blobs` (at most [`MAX_BLOBS`]) of
/// `library`.
pub async fn ask<N: Network>(
    network: &N,
    peer: &PeerId,
    library: &str,
    blobs: &[BlobId],
) -> Result<Ticket, String> {
    let request = Request {
        library: library.to_owned(),
        blobs: blobs.to_vec(),
    };
    let payload = request.encode().map_err(|error| error.to_string())?;
    let reply = network
        .request(peer, PROTOCOL, payload)
        .await
        .map_err(|error| error.to_string())?;
    match Response::decode(&reply).map_err(|error| format!("{peer}: {error}"))? {
        Response::Granted { token, files } => Ok(Ticket { token, files }),
        Response::WrongLibrary => Err(format!("{peer} has another library open")),
        Response::BadRequest(reason) => Err(format!("{peer} refused: {reason}")),
    }
}

/// The tickets this device gives out, and checks when they are used.
pub struct TicketDesk {
    shelf: Arc<dyn Shelf>,
    lifetime: Duration,
    issued: Mutex<HashMap<String, Issued>>,
}

struct Issued {
    requester: PeerId,
    blobs: HashSet<BlobId>,
    expires: Instant,
}

impl TicketDesk {
    pub fn new(shelf: Arc<dyn Shelf>) -> Arc<Self> {
        Self::with_lifetime(shelf, TICKET_LIFETIME)
    }

    /// Tickets that expire sooner (tests).
    pub fn with_lifetime(shelf: Arc<dyn Shelf>, lifetime: Duration) -> Arc<Self> {
        Arc::new(Self {
            shelf,
            lifetime,
            issued: Mutex::new(HashMap::new()),
        })
    }

    /// Answer ticket requests until the network drops the listener. The
    /// listener is registered before this returns.
    pub fn start_server<N: Network>(self: &Arc<Self>, network: &N) -> JoinHandle<()> {
        let mut incoming = network.listen(PROTOCOL);
        let this = Arc::clone(self);
        tokio::spawn(async move {
            while let Some(request) = incoming.recv().await {
                let response = match Request::decode(request.payload()) {
                    Ok(decoded) => this.issue(request.from(), decoded).await,
                    Err(error) => Response::BadRequest(error),
                };
                let bytes = response.encode().unwrap_or_else(|error| {
                    Response::BadRequest(error.to_string())
                        .encode()
                        .expect("a short error always encodes")
                });
                request.respond(bytes);
            }
        })
    }

    /// A ticket for what `requester` may have of `request`.
    pub async fn issue(&self, requester: &PeerId, request: Request) -> Response {
        if request.library != self.shelf.library() {
            return Response::WrongLibrary;
        }
        if !self.shelf.is_member(requester) {
            return Response::BadRequest("not a member".to_owned());
        }
        let files = self.shelf.offer(request.blobs).await;
        let token = new_token();
        let mut issued = lock(&self.issued);
        let now = Instant::now();
        issued.retain(|_, ticket| ticket.expires > now);
        if issued.len() >= MAX_TICKETS
            && let Some(oldest) = issued
                .iter()
                .min_by_key(|(_, ticket)| ticket.expires)
                .map(|(token, _)| token.clone())
        {
            issued.remove(&oldest);
        }
        issued.insert(
            token.clone(),
            Issued {
                requester: requester.clone(),
                blobs: files.iter().map(|(blob, _)| *blob).collect(),
                expires: now + self.lifetime,
            },
        );
        Response::Granted { token, files }
    }

    /// The file of `blob`, if `token` is good for it now.
    pub async fn redeem(&self, token: &str, blob: BlobId) -> Option<PathBuf> {
        let requester = {
            let issued = lock(&self.issued);
            let ticket = issued.get(token)?;
            let good = ticket.expires > Instant::now() && ticket.blobs.contains(&blob);
            good.then(|| ticket.requester.clone())?
        };
        if !self.shelf.is_member(&requester) {
            return None;
        }
        self.shelf.locate(blob).await
    }
}

#[cfg(feature = "lan")]
impl tape_network::files::Tickets for TicketDesk {
    fn redeem(
        &self,
        token: &str,
        blob: BlobId,
    ) -> tape_network::files::FilesFuture<'_, Option<PathBuf>> {
        let token = token.to_owned();
        Box::pin(async move { TicketDesk::redeem(self, &token, blob).await })
    }
}

/// 256 random bits, in hex.
fn new_token() -> String {
    let bytes: [u8; 32] = rand::random();
    let mut token = String::with_capacity(64);
    for byte in bytes {
        let _ = write!(token, "{byte:02x}");
    }
    token
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_round_trip_and_reject_what_does_not_fit() {
        let request = Request {
            library: "lib".into(),
            blobs: vec![BlobId([1; 32]), BlobId([2; 32])],
        };
        assert_eq!(Request::decode(&request.encode().unwrap()), Ok(request));
        let granted = Response::Granted {
            token: "abc".into(),
            files: vec![
                (BlobId([1; 32]), Some("flac".into())),
                (BlobId([2; 32]), None),
            ],
        };
        assert_eq!(Response::decode(&granted.encode().unwrap()), Ok(granted));
        for response in [Response::WrongLibrary, Response::BadRequest("no".into())] {
            assert_eq!(Response::decode(&response.encode().unwrap()), Ok(response));
        }
        // An unsafe extension is dropped.
        let unsafe_extension = Response::Granted {
            token: "abc".into(),
            files: vec![(BlobId([1; 32]), Some("../x".into()))],
        };
        assert_eq!(
            Response::decode(&unsafe_extension.encode().unwrap()),
            Ok(Response::Granted {
                token: "abc".into(),
                files: vec![(BlobId([1; 32]), None)],
            })
        );
        // Too many files, trailing bytes, a short blob id.
        let too_many = Request {
            library: "lib".into(),
            blobs: vec![BlobId([0; 32]); MAX_BLOBS + 1],
        };
        assert!(Request::decode(&too_many.encode().unwrap()).is_err());
        let mut trailing = Response::WrongLibrary.encode().unwrap();
        trailing.push(0);
        assert!(Response::decode(&trailing).is_err());
        let mut short = Encoder::default();
        short.text("lib").unwrap();
        short.u32(1);
        short.bytes(&[1; 31]);
        assert!(Request::decode(&short.finish()).is_err());
    }

    #[test]
    fn malformed_answers_are_refused() {
        let granted = Response::Granted {
            token: "abc".into(),
            files: vec![(BlobId([1; 32]), Some("flac".into()))],
        }
        .encode()
        .unwrap();
        // Every truncation of a valid answer.
        for end in 0..granted.len() {
            assert!(Response::decode(&granted[..end]).is_err(), "{end}");
        }
        // An unknown kind of answer.
        assert!(Response::decode(&[9]).is_err());
        // More files than a ticket covers.
        let mut many = Encoder::default();
        many.u8(0);
        many.text("abc").unwrap();
        many.u32(MAX_BLOBS as u32 + 1);
        assert!(Response::decode(&many.finish()).is_err());
    }

    #[test]
    fn tokens_are_long_and_fresh() {
        let token = new_token();
        assert_eq!(token.len(), 64);
        assert!(token.bytes().all(|byte| byte.is_ascii_hexdigit()));
        assert_ne!(token, new_token());
    }
}
