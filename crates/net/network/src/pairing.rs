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
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ring::hmac;
use spake2::{Ed25519Group, Identity as SpakeIdentity, Password, Spake2};
use tape_core::ops::DeviceKey;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::{mpsc, oneshot};
use tokio::time::Instant;
use tokio_rustls::TlsConnector;

use crate::identity::key_of_certificate;
use crate::lan::{DEFAULT_PORT, Inner, LanNetwork, lock};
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
}

/// An open invitation: show `code`, then wait for a device on `requests`.
#[derive(Debug)]
pub struct Invitation {
    pub code: PairingCode,
    pub requests: mpsc::Receiver<JoinRequest>,
}

/// A device that typed the right code, waiting for the app's decision. The
/// app adds it to the library (`AddDevice`) before accepting, so that the
/// device is trusted when it connects to sync. Dropping it declines.
#[derive(Debug)]
pub struct JoinRequest {
    pub key: DeviceKey,
    pub name: String,
    /// Where the device connected from (its listening port is learned when
    /// it syncs).
    pub address: IpAddr,
    decision: oneshot::Sender<bool>,
}

impl JoinRequest {
    pub fn accept(self) {
        let _ = self.decision.send(true);
    }

    pub fn decline(self) {
        let _ = self.decision.send(false);
    }
}

/// What the joining device learns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Joined {
    pub inviter: DeviceKey,
    /// Where to sync with the inviter.
    pub address: SocketAddr,
    pub library: InvitedLibrary,
}

/// The inviter's side: at most one open invitation.
#[derive(Debug, Default)]
pub(crate) struct Host {
    open: Mutex<Option<Open>>,
}

#[derive(Debug)]
struct Open {
    password: String,
    library: InvitedLibrary,
    expires: Instant,
    attempts_left: u8,
    requests: mpsc::Sender<JoinRequest>,
    /// One exchange at a time.
    busy: bool,
}

impl LanNetwork {
    /// Open an invitation to `library`, replacing any previous one. The
    /// code carries `address`, which must be a private IPv4 address of this
    /// device (see [`private_addresses`]).
    pub fn invite(
        &self,
        library: InvitedLibrary,
        address: Ipv4Addr,
    ) -> Result<Invitation, PairingError> {
        let bits = pairing_code::token_bits(DEFAULT_LENGTH)?;
        let token = rand::random::<u64>() & ((1 << bits) - 1);
        let code = PairingCode::new(address, token, DEFAULT_LENGTH)?;
        let (sender, requests) = mpsc::channel(1);
        *lock(&self.inner().pairing.open) = Some(Open {
            password: code.to_text(),
            library,
            expires: Instant::now() + INVITATION_LIFETIME,
            attempts_left: MAX_ATTEMPTS,
            requests: sender,
            busy: false,
        });
        Ok(Invitation { code, requests })
    }

    /// Close the open invitation, if any.
    pub fn cancel_invitation(&self) {
        *lock(&self.inner().pairing.open) = None;
    }

    /// Join a library with a code typed by the user. The inviter is
    /// reached at the code's address on the default port.
    pub async fn join(&self, code: &str, device_name: &str) -> Result<Joined, PairingError> {
        let code = PairingCode::parse(code)?;
        let address = SocketAddr::V4(SocketAddrV4::new(code.address(), DEFAULT_PORT));
        self.join_at(&code, address, device_name).await
    }

    /// [`LanNetwork::join`] at a given address, ignoring the code's
    /// (tests, and devices not on the default port).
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
    let library = decode_welcome(&welcome).ok_or(PairingError::Declined)?;
    Ok(Joined {
        inviter,
        address,
        library,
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
    let Some((password, library, requests)) = take_turn(&inner) else {
        // No open invitation (none, expired, used, or busy): say so with an
        // empty reply, after reading the joiner's message so that closing
        // does not reset the connection before the reply is read.
        let refuse = async {
            read_frame(&mut stream).await?;
            write_frame(&mut stream, &[]).await?;
            let _ = stream.shutdown().await;
            Ok::<_, PairingError>(())
        };
        let _ = tokio::time::timeout(EXCHANGE_TIMEOUT, refuse).await;
        return;
    };
    let exchange = tokio::time::timeout(
        EXCHANGE_TIMEOUT,
        prove(&inner, &mut stream, &password, joiner),
    )
    .await;
    let name = match exchange {
        Ok(Ok(name)) => name,
        Ok(Err(Proof::Wrong)) => {
            finish_turn(&inner, true);
            return;
        }
        // No guess was made: an attempt is not used.
        Ok(Err(Proof::Broken)) | Err(_) => {
            finish_turn(&inner, false);
            return;
        }
    };
    let (decision, decided) = oneshot::channel();
    let request = JoinRequest {
        key: joiner,
        name,
        address: remote.ip(),
        decision,
    };
    let accepted = requests.send(request).await.is_ok()
        && matches!(
            tokio::time::timeout(DECISION_TIMEOUT, decided).await,
            Ok(Ok(true))
        );
    if accepted {
        *lock(&inner.pairing.open) = None;
        let _ = write_frame(&mut stream, &encode_welcome(&library)).await;
        let _ = stream.shutdown().await;
    } else {
        finish_turn(&inner, false);
    }
}

enum Proof {
    /// The joiner's tag did not match: a wrong code (or an attacker's
    /// guess). Counts as an attempt.
    Wrong,
    /// The connection failed before a guess was made.
    Broken,
}

async fn prove<S>(
    inner: &Inner,
    stream: &mut tokio_rustls::server::TlsStream<S>,
    password: &str,
    joiner: DeviceKey,
) -> Result<String, Proof>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let (_, connection) = stream.get_ref();
    let exporter = exporter(connection.export_keying_material([0; 32], EXPORTER_LABEL, None))
        .map_err(|_| Proof::Broken)?;
    let inviter = inner.identity.key();

    let message = read_frame(stream).await.map_err(|_| Proof::Broken)?;
    let (spake, reply) = Spake2::<Ed25519Group>::start_a(
        &Password::new(password),
        &SpakeIdentity::new(b"tape inviter"),
        &SpakeIdentity::new(b"tape joiner"),
    );
    write_frame(stream, &reply)
        .await
        .map_err(|_| Proof::Broken)?;
    let key = spake.finish(&message).map_err(|_| Proof::Broken)?;
    let key = hmac::Key::new(hmac::HMAC_SHA256, &key);

    let their_tag = read_frame(stream).await.map_err(|_| Proof::Broken)?;
    hmac::verify(
        &key,
        &transcript(b"joiner", &exporter, &inviter, &joiner),
        &their_tag,
    )
    .map_err(|_| Proof::Wrong)?;
    write_frame(
        stream,
        tag(&key, b"inviter", &exporter, &inviter, &joiner).as_ref(),
    )
    .await
    .map_err(|_| Proof::Broken)?;
    let name = read_frame(stream).await.map_err(|_| Proof::Broken)?;
    String::from_utf8(name)
        .ok()
        .filter(|name| !name.trim().is_empty())
        .ok_or(Proof::Broken)
}

/// Start an exchange if an invitation is open, not expired, and not busy.
fn take_turn(inner: &Inner) -> Option<(String, InvitedLibrary, mpsc::Sender<JoinRequest>)> {
    let mut open = lock(&inner.pairing.open);
    let invitation = open.as_mut()?;
    if invitation.expires <= Instant::now() {
        *open = None;
        return None;
    }
    if invitation.busy {
        return None;
    }
    invitation.busy = true;
    Some((
        invitation.password.clone(),
        invitation.library.clone(),
        invitation.requests.clone(),
    ))
}

/// End an exchange that did not pair. A wrong code uses an attempt.
fn finish_turn(inner: &Inner, wrong_code: bool) {
    let mut open = lock(&inner.pairing.open);
    if let Some(invitation) = open.as_mut() {
        invitation.busy = false;
        if wrong_code {
            invitation.attempts_left = invitation.attempts_left.saturating_sub(1);
            if invitation.attempts_left == 0 {
                *open = None;
            }
        }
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

fn encode_welcome(library: &InvitedLibrary) -> Vec<u8> {
    let mut bytes = Vec::new();
    for text in [&library.id, &library.name] {
        bytes.extend_from_slice(&(text.len() as u16).to_le_bytes());
        bytes.extend_from_slice(text.as_bytes());
    }
    bytes
}

fn decode_welcome(mut bytes: &[u8]) -> Option<InvitedLibrary> {
    let mut texts = Vec::new();
    for _ in 0..2 {
        let (length, rest) = bytes.split_first_chunk::<2>()?;
        let length = u16::from_le_bytes(*length) as usize;
        let (text, rest) = rest.split_at_checked(length)?;
        texts.push(String::from_utf8(text.to_vec()).ok()?);
        bytes = rest;
    }
    let name = texts.pop()?;
    let id = texts.pop()?;
    bytes.is_empty().then_some(InvitedLibrary { id, name })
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
        };
        assert_eq!(decode_welcome(&encode_welcome(&library)), Some(library));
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
        };
        let invitation = laptop.invite(library, Ipv4Addr::new(10, 0, 0, 2)).unwrap();
        lock(&laptop.inner().pairing.open).as_mut().unwrap().expires = Instant::now();
        let address = SocketAddr::from((Ipv4Addr::LOCALHOST, laptop.local_addr().port()));
        assert_eq!(
            phone.join_at(&invitation.code, address, "Phone").await,
            Err(PairingError::WrongCode)
        );
        assert!(lock(&laptop.inner().pairing.open).is_none());
    }

    #[test]
    fn private_addresses_are_private() {
        for address in private_addresses() {
            assert!(pairing_code::encode_address(address).is_ok(), "{address}");
        }
    }
}
