//! Pairing with SPAKE2 on the normalized invitation code (ADR 0004).
//! Fresh TLS certificates disclose no device identity. SPAKE2 confirmation
//! binds its shared key to this session's TLS exporter and distinct role labels.
//! Rendezvous channels stop there. Library pairing then exchanges signed keys.
//! The welcome carries the library's static credential for the first sync.
//! Invitations expire after five minutes, three guesses, or one success.

mod channel;
pub use channel::{Channel, accept_channel, connect_channel};

use std::fmt;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ring::hmac;
use spake2::{Ed25519Group, Identity as SpakeIdentity, Password, Spake2};
use tape_core::ops::{DeviceId, DeviceKey, DiscoverySecret};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::{mpsc, oneshot};
use tokio::time::Instant;
use tokio_rustls::TlsConnector;

use crate::lan::{Inner, LanNetwork, lock};
use crate::pairing_code::{self, DEFAULT_LENGTH, PairingCode, PairingCodeError};
use crate::tls::{self, ALPN_PAIR};

pub const INVITATION_LIFETIME: Duration = Duration::from_secs(5 * 60);
pub const MAX_ATTEMPTS: u8 = 3;

/// How long the inviting app may take to accept a device.
const DECISION_TIMEOUT: Duration = Duration::from_secs(60);
/// How long one pairing exchange may take, decision excluded.
const EXCHANGE_TIMEOUT: Duration = Duration::from_secs(20);
const MAX_FRAME: usize = 4096;
const EXPORTER_LABEL: &[u8] = b"EXPORTER-tape-pairing";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PairingError {
    Code(PairingCodeError),
    /// No device answered at the code's address.
    Unreachable(SocketAddr),
    /// The inviter refused the code: wrong, expired, or already used.
    WrongCode,
    /// The inviting device declined this device.
    Declined,
    /// The other device broke the exchange.
    Protocol(String),
    /// No private IPv4 address to put in a code.
    NoLocalAddress,
}

impl fmt::Display for PairingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Code(error) => error.fmt(f),
            Self::Unreachable(address) => write!(
                f,
                "No device answered at {address}. Check the code and make sure both devices are on the same network."
            ),
            Self::WrongCode => f.write_str(
                "Wrong pairing code. It may have a typo, have expired, or have already been used.",
            ),
            Self::Declined => f.write_str("The other device declined the pairing request."),
            Self::Protocol(message) => write!(f, "Pairing failed: {message}"),
            Self::NoLocalAddress => {
                f.write_str("This device has no local network address to share.")
            }
        }
    }
}

impl std::error::Error for PairingError {}

impl From<PairingCodeError> for PairingError {
    fn from(error: PairingCodeError) -> Self {
        Self::Code(error)
    }
}

/// The library a device is invited to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvitedLibrary {
    pub id: String,
    pub name: String,
    /// The inviter's device id in that library, so that the joining
    /// device records it as a member before its first sync.
    pub inviter: DeviceId,
    pub secret: DiscoverySecret,
}

/// An open invitation: show `code`, then wait for a device on `requests`.
#[derive(Debug)]
pub struct Invitation {
    /// Identifies this invitation, to close it without touching a newer one
    /// ([`LanNetwork::close_invitation`]).
    pub id: u64,
    pub code: PairingCode,
    pub requests: mpsc::Receiver<JoinRequest>,
}

/// A device that typed the right code, waiting for the app's decision. The
/// app draws its device id and adds it to the library (`AddDevice`) before
/// accepting, so that the device is trusted when it connects to sync.
/// Dropping it declines.
#[derive(Debug)]
pub struct JoinRequest {
    pub key: DeviceKey,
    pub name: String,
    /// Where the device connected from (its listening port is learned when
    /// it syncs).
    pub address: IpAddr,
    decision: oneshot::Sender<Option<DeviceId>>,
}

impl JoinRequest {
    /// Accept the device as a member under `device`, its device id in the
    /// library, which it learns now.
    pub fn accept(self, device: DeviceId) {
        let _ = self.decision.send(Some(device));
    }

    pub fn decline(self) {
        let _ = self.decision.send(None);
    }
}

/// What the joining device learns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Joined {
    pub inviter: DeviceKey,
    pub inviter_name: String,
    /// Where to sync with the inviter.
    pub address: SocketAddr,
    pub library: InvitedLibrary,
    /// This device's device id in the library, drawn by the inviter.
    pub device: DeviceId,
}

/// The inviter's side: at most one open invitation.
#[derive(Debug, Default)]
pub(crate) struct Host {
    open: Mutex<Option<Open>>,
    generations: AtomicU64,
}

struct Open {
    /// Exchanges act only on the invitation they started with.
    generation: u64,
    password: String,
    library: InvitedLibrary,
    inviter_name: String,
    expires: Instant,
    /// Reserved when a guess is checked, so that concurrent exchanges
    /// cannot test more codes than this.
    attempts_left: u8,
    requests: mpsc::Sender<JoinRequest>,
}

impl fmt::Debug for Open {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Open")
            .field("generation", &self.generation)
            .field("library", &self.library)
            .field("attempts_left", &self.attempts_left)
            .finish_non_exhaustive()
    }
}

/// What an exchange needs from the invitation it started with.
struct Turn {
    generation: u64,
    password: String,
}

impl LanNetwork {
    /// Open an invitation to `library`, replacing any previous one. The
    /// code carries the listening port and `address`, a private IPv4 address of this
    /// device (see [`private_addresses`]).
    pub fn invite(
        &self,
        library: InvitedLibrary,
        inviter_name: &str,
        address: Ipv4Addr,
    ) -> Result<Invitation, PairingError> {
        let bits = pairing_code::token_bits(DEFAULT_LENGTH)?;
        let token = rand::random::<u64>() & ((1 << bits) - 1);
        let code = PairingCode::new(address, self.local_addr().port(), token, DEFAULT_LENGTH)?;
        let (sender, requests) = mpsc::channel(1);
        let generation =
            self.inner()
                .pairing
                .open(code.to_text(), library, inviter_name.to_owned(), sender);
        Ok(Invitation {
            id: generation,
            code,
            requests,
        })
    }

    /// Close the open invitation, if any.
    pub fn cancel_invitation(&self) {
        self.inner().pairing.close(None);
    }

    /// Close invitation `id` if it is still the open one. Returns whether it
    /// was.
    pub fn close_invitation(&self, id: u64) -> bool {
        self.inner().pairing.close(Some(id))
    }

    /// Join a library with a code typed by the user. The inviter is
    /// reached at the address and port carried in the code.
    pub async fn join(&self, code: &str, device_name: &str) -> Result<Joined, PairingError> {
        let code = PairingCode::parse(code)?;
        let address = SocketAddr::V4(SocketAddrV4::new(code.address(), code.port()));
        self.join_at(&code, address, device_name).await
    }

    /// [`LanNetwork::join`] at a given address, ignoring the code's
    /// (tests use localhost, which cannot be encoded).
    pub async fn join_at(
        &self,
        code: &PairingCode,
        address: SocketAddr,
        device_name: &str,
    ) -> Result<Joined, PairingError> {
        let inner = Arc::clone(self.inner());
        let exchange = join(&inner, code, address, device_name);
        tokio::time::timeout(EXCHANGE_TIMEOUT + DECISION_TIMEOUT, exchange)
            .await
            .unwrap_or_else(|_| Err(PairingError::Protocol("timed out".to_owned())))
    }
}

async fn join(
    inner: &Inner,
    code: &PairingCode,
    address: SocketAddr,
    device_name: &str,
) -> Result<Joined, PairingError> {
    let tcp = tokio::time::timeout(inner.config.connect_timeout, TcpStream::connect(address))
        .await
        .ok()
        .and_then(Result::ok)
        .ok_or(PairingError::Unreachable(address))?;
    let config =
        tls::client_config(ALPN_PAIR).map_err(|error| PairingError::Protocol(error.to_string()))?;
    let mut stream = TlsConnector::from(Arc::new(config))
        .connect(tls::server_name(), tcp)
        .await
        .map_err(|_| PairingError::Unreachable(address))?;
    let exporter = authenticate_client(&mut stream, ALPN_PAIR, &code.to_text()).await?;
    let inviter = crate::auth::receive_identity(&mut stream, &exporter, true)
        .await
        .ok_or_else(|| PairingError::Protocol("invalid inviter proof".into()))?;
    crate::auth::send_identity(&mut stream, &inner.identity, &exporter, false)
        .await
        .ok_or_else(|| PairingError::Protocol("identity exchange failed".into()))?;
    write_frame(&mut stream, device_name.as_bytes()).await?;
    let welcome = read_frame(&mut stream)
        .await
        .map_err(|_| PairingError::Declined)?;
    let (library, inviter_name, device) = decode_welcome(&welcome).ok_or(PairingError::Declined)?;
    Ok(Joined {
        inviter,
        inviter_name,
        address,
        library,
        device,
    })
}

/// The inviter's side of one pairing connection.
pub(crate) async fn serve<S>(
    inner: Arc<Inner>,
    mut stream: tokio_rustls::server::TlsStream<S>,
    remote: SocketAddr,
) where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let Some(turn) = inner.pairing.take_turn() else {
        refuse(&mut stream).await;
        return;
    };
    let exchange = tokio::time::timeout(EXCHANGE_TIMEOUT, prove(&inner, &mut stream, &turn));
    let Ok(Ok((joiner, name, (requests, library, inviter_name)))) = exchange.await else {
        let _ = stream.shutdown().await;
        return;
    };
    let (decision, decided) = oneshot::channel();
    let request = JoinRequest {
        key: joiner,
        name,
        address: remote.ip(),
        decision,
    };
    if requests.send(request).await.is_err() {
        return;
    }
    if let Ok(Ok(Some(device))) = tokio::time::timeout(DECISION_TIMEOUT, decided).await {
        let welcome = encode_welcome(&library, &inviter_name, device);
        let _ = write_frame(&mut stream, &welcome).await;
        let _ = stream.shutdown().await;
    }
}

/// No usable invitation (none, expired, used, out of attempts): say so with
/// an empty reply, after reading the joiner's message so that closing does
/// not reset the connection before the reply is read.
async fn refuse<S: AsyncRead + AsyncWrite + Unpin>(stream: &mut S) {
    let refusal = async {
        read_frame(stream).await?;
        write_frame(stream, &[]).await?;
        let _ = stream.shutdown().await;
        Ok::<_, PairingError>(())
    };
    let _ = tokio::time::timeout(EXCHANGE_TIMEOUT, refusal).await;
}

/// The key exchange and the joiner's proof. On success the invitation is
/// used: it is closed, and its channel to the app returned.
async fn prove<S>(
    inner: &Inner,
    stream: &mut tokio_rustls::server::TlsStream<S>,
    turn: &Turn,
) -> Result<(DeviceKey, String, Claimed), PairingError>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let (exporter, (requests, library, inviter_name)) = authenticate_server(
        stream,
        &turn.password,
        || inner.pairing.reserve_attempt(turn.generation),
        || inner.pairing.claim(turn.generation),
    )
    .await?;
    crate::auth::send_identity(stream, &inner.identity, &exporter, true)
        .await
        .ok_or_else(|| PairingError::Protocol("identity exchange failed".into()))?;
    let joiner = crate::auth::receive_identity(stream, &exporter, false)
        .await
        .ok_or_else(|| PairingError::Protocol("invalid joiner proof".into()))?;
    let name = read_frame(stream).await?;
    let name = String::from_utf8(name)
        .ok()
        .filter(|name| !name.trim().is_empty())
        .ok_or_else(|| PairingError::Protocol("no device name".to_owned()))?;
    Ok((joiner, name, (requests, library, inviter_name)))
}

async fn authenticate_client<S: AsyncRead + AsyncWrite + Unpin>(
    stream: &mut tokio_rustls::client::TlsStream<S>,
    alpn: &[u8],
    password: &str,
) -> Result<[u8; 32], PairingError> {
    let (_, connection) = stream.get_ref();
    if connection.alpn_protocol() != Some(alpn) {
        return Err(PairingError::WrongCode);
    }
    let exporter = exporter(connection.export_keying_material([0; 32], EXPORTER_LABEL, None))?;

    let (spake, message) = Spake2::<Ed25519Group>::start_b(
        &Password::new(password),
        &SpakeIdentity::new(b"tape inviter"),
        &SpakeIdentity::new(b"tape joiner"),
    );
    write_frame(stream, &message).await?;
    let reply = read_frame(stream).await?;
    if reply.is_empty() {
        return Err(PairingError::WrongCode);
    }
    let key = spake
        .finish(&reply)
        .map_err(|_| PairingError::Protocol("bad key exchange message".to_owned()))?;
    let key = hmac::Key::new(hmac::HMAC_SHA256, &key);

    write_frame(stream, tag(&key, b"joiner", &exporter).as_ref()).await?;
    let their_tag = read_frame(stream)
        .await
        .map_err(|_| PairingError::WrongCode)?;
    if their_tag.is_empty() {
        return Err(PairingError::WrongCode);
    }
    hmac::verify(&key, &transcript(b"inviter", &exporter), &their_tag)
        .map_err(|_| PairingError::WrongCode)?;

    Ok(exporter)
}

async fn authenticate_server<S: AsyncRead + AsyncWrite + Unpin, T>(
    stream: &mut tokio_rustls::server::TlsStream<S>,
    password: &str,
    reserve: impl FnOnce() -> bool,
    claim: impl FnOnce() -> Option<T>,
) -> Result<([u8; 32], T), PairingError> {
    let broken = |_| PairingError::Protocol("pairing exchange failed".to_owned());
    let (_, connection) = stream.get_ref();
    let exporter = exporter(connection.export_keying_material([0; 32], EXPORTER_LABEL, None))?;

    let message = read_frame(stream).await?;
    let (spake, reply) = Spake2::<Ed25519Group>::start_a(
        &Password::new(password),
        &SpakeIdentity::new(b"tape inviter"),
        &SpakeIdentity::new(b"tape joiner"),
    );
    write_frame(stream, &reply).await?;
    let key = spake.finish(&message).map_err(broken)?;
    let key = hmac::Key::new(hmac::HMAC_SHA256, &key);

    let their_tag = read_frame(stream).await?;
    // Checking the tag is a guess of the code: it uses an attempt.
    if !reserve() {
        return Err(PairingError::WrongCode);
    }
    hmac::verify(&key, &transcript(b"joiner", &exporter), &their_tag)
        .map_err(|_| PairingError::WrongCode)?;
    let claimed = claim().ok_or(PairingError::WrongCode)?;
    write_frame(stream, tag(&key, b"inviter", &exporter).as_ref()).await?;
    Ok((exporter, claimed))
}

/// What an exchange gets from [`Host::claim`] to finish.
type Claimed = (mpsc::Sender<JoinRequest>, InvitedLibrary, String);

impl Host {
    /// Open an invitation, replacing any previous one; returns its
    /// generation.
    fn open(
        &self,
        password: String,
        library: InvitedLibrary,
        inviter_name: String,
        requests: mpsc::Sender<JoinRequest>,
    ) -> u64 {
        let generation = self.generations.fetch_add(1, Ordering::Relaxed) + 1;
        *lock(&self.open) = Some(Open {
            generation,
            password,
            library,
            inviter_name,
            expires: Instant::now() + INVITATION_LIFETIME,
            attempts_left: MAX_ATTEMPTS,
            requests,
        });
        generation
    }

    /// Close the open invitation, or only invitation `generation`. Returns
    /// whether one was closed.
    fn close(&self, generation: Option<u64>) -> bool {
        let mut open = lock(&self.open);
        let matches = open
            .as_ref()
            .is_some_and(|open| generation.is_none_or(|generation| open.generation == generation));
        if matches {
            *open = None;
        }
        matches
    }

    /// Start an exchange if an invitation is open, not expired, and has
    /// attempts left.
    fn take_turn(&self) -> Option<Turn> {
        let mut open = lock(&self.open);
        let invitation = open.as_ref()?;
        if invitation.expires <= Instant::now() || invitation.attempts_left == 0 {
            *open = None;
            return None;
        }
        Some(Turn {
            generation: invitation.generation,
            password: invitation.password.clone(),
        })
    }

    /// Use an attempt of the invitation `generation`. `false` if that
    /// invitation is no longer open, expired, or has no attempts left (then
    /// it is closed).
    fn reserve_attempt(&self, generation: u64) -> bool {
        let mut open = lock(&self.open);
        let Some(invitation) = open.as_mut().filter(|open| open.generation == generation) else {
            return false;
        };
        if invitation.attempts_left == 0 || invitation.expires <= Instant::now() {
            *open = None;
            return false;
        }
        invitation.attempts_left -= 1;
        true
    }

    /// Close the invitation `generation` after a right code, returning what
    /// the exchange needs to finish. `None` if another exchange used it
    /// first, or it was replaced or closed.
    fn claim(&self, generation: u64) -> Option<Claimed> {
        let mut open = lock(&self.open);
        if open.as_ref()?.generation != generation {
            return None;
        }
        let invitation = open.take()?;
        Some((
            invitation.requests,
            invitation.library,
            invitation.inviter_name,
        ))
    }
}

fn exporter(result: Result<[u8; 32], rustls::Error>) -> Result<[u8; 32], PairingError> {
    result.map_err(|error| PairingError::Protocol(error.to_string()))
}

fn transcript(role: &[u8], exporter: &[u8; 32]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(role.len() + 32);
    bytes.extend_from_slice(role);
    bytes.extend_from_slice(exporter);
    bytes
}

fn tag(key: &hmac::Key, role: &[u8], exporter: &[u8; 32]) -> hmac::Tag {
    hmac::sign(key, &transcript(role, exporter))
}

/// The library's id and name and the inviter's name (each a length on two
/// bytes, then UTF-8), then the inviter's and the joiner's device ids (8
/// bytes each), little-endian, followed by the 32-byte library credential.
fn encode_welcome(library: &InvitedLibrary, inviter_name: &str, joiner: DeviceId) -> Vec<u8> {
    let mut bytes = Vec::new();
    for text in [library.id.as_str(), library.name.as_str(), inviter_name] {
        bytes.extend_from_slice(&(text.len() as u16).to_le_bytes());
        bytes.extend_from_slice(text.as_bytes());
    }
    bytes.extend_from_slice(&library.inviter.0.to_le_bytes());
    bytes.extend_from_slice(&joiner.0.to_le_bytes());
    bytes.extend_from_slice(&library.secret.0);
    bytes
}

fn decode_welcome(mut bytes: &[u8]) -> Option<(InvitedLibrary, String, DeviceId)> {
    let mut texts = Vec::new();
    for _ in 0..3 {
        let (length, rest) = bytes.split_first_chunk::<2>()?;
        let length = u16::from_le_bytes(*length) as usize;
        let (text, rest) = rest.split_at_checked(length)?;
        texts.push(String::from_utf8(text.to_vec()).ok()?);
        bytes = rest;
    }
    let (inviter, rest) = bytes.split_first_chunk::<8>()?;
    let (joiner, rest) = rest.split_first_chunk::<8>()?;
    let (secret, rest) = rest.split_first_chunk::<32>()?;
    if !rest.is_empty() {
        return None;
    }
    let inviter_name = texts.pop()?;
    let name = texts.pop()?;
    let id = texts.pop()?;
    let library = InvitedLibrary {
        id,
        name,
        inviter: DeviceId(u64::from_le_bytes(*inviter)),
        secret: DiscoverySecret(*secret),
    };
    Some((library, inviter_name, DeviceId(u64::from_le_bytes(*joiner))))
}

async fn write_frame<S: AsyncWrite + Unpin>(
    stream: &mut S,
    bytes: &[u8],
) -> Result<(), PairingError> {
    let length = u16::try_from(bytes.len())
        .map_err(|_| PairingError::Protocol("message too long".to_owned()))?;
    let mut frame = Vec::with_capacity(2 + bytes.len());
    frame.extend_from_slice(&length.to_le_bytes());
    frame.extend_from_slice(bytes);
    stream
        .write_all(&frame)
        .await
        .map_err(|error| PairingError::Protocol(error.to_string()))?;
    stream
        .flush()
        .await
        .map_err(|error| PairingError::Protocol(error.to_string()))
}

async fn read_frame<S: AsyncRead + Unpin>(stream: &mut S) -> Result<Vec<u8>, PairingError> {
    let mut length = [0; 2];
    stream
        .read_exact(&mut length)
        .await
        .map_err(|error| PairingError::Protocol(error.to_string()))?;
    let length = u16::from_le_bytes(length) as usize;
    if length > MAX_FRAME {
        return Err(PairingError::Protocol("message too long".to_owned()));
    }
    let mut bytes = vec![0; length];
    stream
        .read_exact(&mut bytes)
        .await
        .map_err(|error| PairingError::Protocol(error.to_string()))?;
    Ok(bytes)
}

/// This device's private IPv4 addresses, the one used to reach other
/// networks (the default route) first. The first is what to put in a code;
/// let the user choose when there are several.
pub fn private_addresses() -> Vec<Ipv4Addr> {
    let mut addresses: Vec<Ipv4Addr> = if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|interface| match interface.ip() {
            IpAddr::V4(address) if !interface.is_loopback() => Some(address),
            _ => None,
        })
        .filter(|address| pairing_code::encode_address(*address).is_ok())
        .collect();
    addresses.sort();
    addresses.dedup();
    if let Some(preferred) = default_route_address()
        && let Some(position) = addresses.iter().position(|address| *address == preferred)
    {
        let preferred = addresses.remove(position);
        addresses.insert(0, preferred);
    }
    addresses
}

/// The local address the system would use to reach the internet. Connecting
/// a UDP socket sends nothing.
fn default_route_address() -> Option<Ipv4Addr> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    socket.connect((Ipv4Addr::new(192, 0, 2, 1), 9)).ok()?;
    match socket.local_addr().ok()?.ip() {
        IpAddr::V4(address) => Some(address),
        IpAddr::V6(_) => None,
    }
}

#[cfg(test)]
mod tests;
