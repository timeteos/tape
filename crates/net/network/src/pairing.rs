//! Pairing (ADR 0004): a member of a library shows a code, the new device
//! types it, and both learn each other's key.
//!
//! Over a TLS connection whose certificates are not trusted yet (ALPN
//! `tape-pair/1`):
//!
//! ```text
//! joiner                                         inviter
//!   SPAKE2 message (side B)            ------>
//!                                      <------   SPAKE2 message (side A)
//!   both derive a key K from the code; nobody without the code can
//!   confirm K: one guess per attempt, nothing to test offline
//!   tag_B = HMAC(K, "joiner" | exporter | key_A | key_B)  ------>
//!                                      <------   tag_A, once tag_B is right
//!   device name                        ------>
//!                                      <------   library id and name, once
//!                                                the app accepted the device
//! ```
//!
//! The exporter is a secret of this TLS session, and the tags cover both
//! certificates' keys: a device in the middle would hold two sessions with
//! different exporters, and cannot produce matching tags.
//!
//! An invitation expires after [`INVITATION_LIFETIME`], after
//! [`MAX_ATTEMPTS`] wrong codes, or once used. The token never leaves the
//! device and is never logged.

use std::fmt;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ring::hmac;
use spake2::{Ed25519Group, Identity as SpakeIdentity, Password, Spake2};
use tape_core::ops::{DeviceId, DeviceKey};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::{mpsc, oneshot};
use tokio::time::Instant;
use tokio_rustls::TlsConnector;

use crate::identity::key_of_certificate;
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
                "no device answered at {address}: check that both devices are on the same network"
            ),
            Self::WrongCode => f.write_str("the code is wrong, expired, or already used"),
            Self::Declined => f.write_str("the other device declined"),
            Self::Protocol(message) => write!(f, "pairing failed: {message}"),
            Self::NoLocalAddress => {
                f.write_str("this device has no address on a local network to share")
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
    let config = tls::client_config(&inner.identity, ALPN_PAIR)
        .map_err(|error| PairingError::Protocol(error.to_string()))?;
    let mut stream = TlsConnector::from(Arc::new(config))
        .connect(tls::server_name(), tcp)
        .await
        .map_err(|_| PairingError::Unreachable(address))?;
    let (_, connection) = stream.get_ref();
    let inviter = connection
        .peer_certificates()
        .and_then(|certificates| certificates.first())
        .and_then(key_of_certificate)
        .ok_or_else(|| PairingError::Protocol("the inviter has no device key".to_owned()))?;
    let exporter = exporter(connection.export_keying_material([0; 32], EXPORTER_LABEL, None))?;
    let joiner = inner.identity.key();

    let (spake, message) = Spake2::<Ed25519Group>::start_b(
        &Password::new(code.to_text()),
        &SpakeIdentity::new(b"tape inviter"),
        &SpakeIdentity::new(b"tape joiner"),
    );
    write_frame(&mut stream, &message).await?;
    let reply = read_frame(&mut stream).await?;
    if reply.is_empty() {
        return Err(PairingError::WrongCode);
    }
    let key = spake
        .finish(&reply)
        .map_err(|_| PairingError::Protocol("bad key exchange message".to_owned()))?;
    let key = hmac::Key::new(hmac::HMAC_SHA256, &key);

    write_frame(
        &mut stream,
        tag(&key, b"joiner", &exporter, &inviter, &joiner).as_ref(),
    )
    .await?;
    let their_tag = read_frame(&mut stream)
        .await
        .map_err(|_| PairingError::WrongCode)?;
    hmac::verify(
        &key,
        &transcript(b"inviter", &exporter, &inviter, &joiner),
        &their_tag,
    )
    .map_err(|_| PairingError::Protocol("the inviter could not prove the code".to_owned()))?;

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
    joiner: DeviceKey,
    remote: SocketAddr,
) where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let Some(turn) = inner.pairing.take_turn() else {
        refuse(&mut stream).await;
        return;
    };
    let exchange =
        tokio::time::timeout(EXCHANGE_TIMEOUT, prove(&inner, &mut stream, &turn, joiner));
    let Ok(Ok((name, (requests, library, inviter_name)))) = exchange.await else {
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
    joiner: DeviceKey,
) -> Result<(String, Claimed), PairingError>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let broken = |_| PairingError::Protocol("pairing exchange failed".to_owned());
    let (_, connection) = stream.get_ref();
    let exporter = exporter(connection.export_keying_material([0; 32], EXPORTER_LABEL, None))?;
    let inviter = inner.identity.key();

    let message = read_frame(stream).await?;
    let (spake, reply) = Spake2::<Ed25519Group>::start_a(
        &Password::new(&turn.password),
        &SpakeIdentity::new(b"tape inviter"),
        &SpakeIdentity::new(b"tape joiner"),
    );
    write_frame(stream, &reply).await?;
    let key = spake.finish(&message).map_err(broken)?;
    let key = hmac::Key::new(hmac::HMAC_SHA256, &key);

    let their_tag = read_frame(stream).await?;
    // Checking the tag is a guess of the code: it uses an attempt.
    if !inner.pairing.reserve_attempt(turn.generation) {
        return Err(PairingError::WrongCode);
    }
    hmac::verify(
        &key,
        &transcript(b"joiner", &exporter, &inviter, &joiner),
        &their_tag,
    )
    .map_err(|_| PairingError::WrongCode)?;
    let (requests, library, inviter_name) = inner
        .pairing
        .claim(turn.generation)
        .ok_or(PairingError::WrongCode)?;
    write_frame(
        stream,
        tag(&key, b"inviter", &exporter, &inviter, &joiner).as_ref(),
    )
    .await?;
    let name = read_frame(stream).await?;
    let name = String::from_utf8(name)
        .ok()
        .filter(|name| !name.trim().is_empty())
        .ok_or_else(|| PairingError::Protocol("no device name".to_owned()))?;
    Ok((name, (requests, library, inviter_name)))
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

fn transcript(
    role: &[u8],
    exporter: &[u8; 32],
    inviter: &DeviceKey,
    joiner: &DeviceKey,
) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(role.len() + 32 + 66);
    bytes.extend_from_slice(role);
    bytes.extend_from_slice(exporter);
    bytes.extend_from_slice(&inviter.0);
    bytes.extend_from_slice(&joiner.0);
    bytes
}

fn tag(
    key: &hmac::Key,
    role: &[u8],
    exporter: &[u8; 32],
    inviter: &DeviceKey,
    joiner: &DeviceKey,
) -> hmac::Tag {
    hmac::sign(key, &transcript(role, exporter, inviter, joiner))
}

/// The library's id and name and the inviter's name (each a length on two
/// bytes, then UTF-8), then the inviter's and the joiner's device ids (8
/// bytes each), little-endian.
fn encode_welcome(library: &InvitedLibrary, inviter_name: &str, joiner: DeviceId) -> Vec<u8> {
    let mut bytes = Vec::new();
    for text in [library.id.as_str(), library.name.as_str(), inviter_name] {
        bytes.extend_from_slice(&(text.len() as u16).to_le_bytes());
        bytes.extend_from_slice(text.as_bytes());
    }
    bytes.extend_from_slice(&library.inviter.0.to_le_bytes());
    bytes.extend_from_slice(&joiner.0.to_le_bytes());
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
mod tests {
    use super::*;

    #[test]
    fn welcome_messages_round_trip() {
        let library = InvitedLibrary {
            id: "lib-1".into(),
            name: "Musique é".into(),
            inviter: DeviceId(u64::MAX - 1),
        };
        let welcome = encode_welcome(&library, "Laptop", DeviceId(3));
        assert_eq!(
            decode_welcome(&welcome),
            Some((library, "Laptop".to_owned(), DeviceId(3)))
        );
        // Truncated, or followed by anything: refused.
        assert_eq!(decode_welcome(&welcome[..welcome.len() - 1]), None);
        assert_eq!(decode_welcome(&[welcome.as_slice(), &[0]].concat()), None);
        assert_eq!(decode_welcome(&[1, 0]), None);
        assert_eq!(decode_welcome(&[]), None);
    }

    #[tokio::test]
    async fn an_expired_invitation_is_refused() {
        use crate::identity::Identity;
        use crate::lan::{LanConfig, MemoryPeers};

        let config = LanConfig {
            port: 0,
            ..LanConfig::default()
        };
        let start = || async {
            LanNetwork::start(
                Identity::generate().unwrap(),
                Arc::new(MemoryPeers::new()),
                config.clone(),
            )
            .await
            .unwrap()
        };
        let laptop = start().await;
        let phone = start().await;
        let library = InvitedLibrary {
            id: "l".into(),
            name: "Music".into(),
            inviter: DeviceId(1),
        };
        let invitation = laptop
            .invite(library, "Laptop", Ipv4Addr::new(10, 0, 0, 2))
            .unwrap();
        lock(&laptop.inner().pairing.open).as_mut().unwrap().expires = Instant::now();
        let address = SocketAddr::from((Ipv4Addr::LOCALHOST, laptop.local_addr().port()));
        assert_eq!(
            phone.join_at(&invitation.code, address, "Phone").await,
            Err(PairingError::WrongCode)
        );
        assert!(lock(&laptop.inner().pairing.open).is_none());
    }

    /// The invitation state under interleaved exchanges, without a network.
    mod invitation {
        use super::*;

        fn open(host: &Host) -> u64 {
            let library = InvitedLibrary {
                id: "l".into(),
                name: "Music".into(),
                inviter: DeviceId(1),
            };
            let (requests, _) = mpsc::channel(1);
            host.open("CODE".into(), library, "Laptop".into(), requests)
        }

        fn attempts_left(host: &Host) -> Option<u8> {
            lock(&host.open).as_ref().map(|open| open.attempts_left)
        }

        #[test]
        fn concurrent_guesses_share_the_attempts_and_the_last_may_succeed() {
            let host = Host::default();
            let generation = open(&host);
            // Five exchanges start before any guess is checked.
            let turns: Vec<Turn> = (0..5).map(|_| host.take_turn().unwrap()).collect();
            let reserved: Vec<bool> = turns
                .iter()
                .take(MAX_ATTEMPTS as usize)
                .map(|turn| host.reserve_attempt(turn.generation))
                .collect();
            assert_eq!(reserved, [true; MAX_ATTEMPTS as usize]);
            // The third guess was right: it can still claim.
            assert!(host.claim(generation).is_some());
            // The others find nothing left.
            assert!(!host.reserve_attempt(turns[3].generation));
            assert!(host.claim(generation).is_none());
            assert!(host.take_turn().is_none());
        }

        #[test]
        fn a_guess_beyond_the_attempts_closes_the_invitation() {
            let host = Host::default();
            let generation = open(&host);
            for _ in 0..MAX_ATTEMPTS {
                assert!(host.reserve_attempt(generation));
            }
            assert!(!host.reserve_attempt(generation));
            assert_eq!(attempts_left(&host), None);
            assert!(host.claim(generation).is_none());
        }

        #[test]
        fn only_one_right_guess_claims_the_invitation() {
            let host = Host::default();
            let generation = open(&host);
            let first = host.take_turn().unwrap();
            let second = host.take_turn().unwrap();
            assert!(host.reserve_attempt(first.generation));
            assert!(host.reserve_attempt(second.generation));
            assert!(host.claim(first.generation).is_some());
            assert!(host.claim(second.generation).is_none());
            assert!(!host.close(Some(generation)));
        }

        #[test]
        fn an_exchange_started_on_a_replaced_invitation_cannot_touch_the_new_one() {
            let host = Host::default();
            let old = open(&host);
            let turn = host.take_turn().unwrap();
            let new = open(&host);
            assert_ne!(old, new);
            assert!(!host.reserve_attempt(turn.generation));
            assert!(host.claim(turn.generation).is_none());
            // Closing the old one by id leaves the new one open, untouched.
            assert!(!host.close(Some(old)));
            assert_eq!(attempts_left(&host), Some(MAX_ATTEMPTS));
            assert_eq!(host.take_turn().unwrap().generation, new);
        }

        #[test]
        fn cancelling_or_expiring_during_an_exchange_stops_it() {
            let host = Host::default();
            open(&host);
            let turn = host.take_turn().unwrap();
            host.close(None);
            assert!(!host.reserve_attempt(turn.generation));

            let generation = open(&host);
            let turn = host.take_turn().unwrap();
            lock(&host.open).as_mut().unwrap().expires = Instant::now();
            assert!(!host.reserve_attempt(turn.generation));
            assert_eq!(attempts_left(&host), None);
            assert!(host.claim(generation).is_none());
        }
    }

    #[test]
    fn private_addresses_are_private() {
        for address in private_addresses() {
            assert!(pairing_code::encode_address(address).is_ok(), "{address}");
        }
    }
}
