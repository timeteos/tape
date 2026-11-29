//! The real network (ADR 0004): TLS 1.3 over TCP, HTTP/2 inside.
//!
//! - A request of a protocol is `POST /p/<protocol>` with the payload as
//!   body; the response body is the reply. `404` means no listener.
//! - Sync authenticates the library secret before exchanging signed keys.
//!   Unknown secret holders are allowed unless their keys are removed.
//!   Clients check the expected key before disclosing their own.
//! - Pairing connections (another ALPN) are handed to [`crate::pairing`].
//! - HTTP/1.1 connections (platform downloaders) only reach
//!   `GET /t/<token>/<blob>`, a few at a time
//!   ([`crate::files`]).
//! - Each side tells the other the port it listens on, so a device that
//!   connects to us is remembered at an address we can call back.
//! - A reclaimed listener is detected by a loopback probe and rebound on the same port.

use std::collections::{BTreeSet, HashMap};
use std::convert::Infallible;
use std::fmt;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use bytes::Bytes;
use http_body_util::channel::Channel;
use http_body_util::{BodyExt, Either, Full, Limited};
use hyper::body::Incoming as Body;
use hyper::client::conn::http2::SendRequest;
use hyper::service::service_fn;
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::rt::{TokioExecutor, TokioIo, TokioTimer};
use tape_core::ops::{DeviceKey, DiscoverySecret};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Semaphore, mpsc, oneshot, watch};
use tokio::task::JoinHandle;
use tokio_rustls::{TlsAcceptor, TlsConnector};

pub(crate) use crate::PORT_HEADER_NAME as PORT_HEADER;
use crate::identity::{Identity, peer_id_of};
use crate::tls::{self, ALPN_PAIR, ALPN_SYNC};
use crate::{Incoming, Network, NetworkError, PeerId, Protocol};

/// Largest request or response body accepted.
const MAX_BODY: usize = 32 << 20;

/// The sending half of an HTTP/2 connection.
pub(crate) type Sender = SendRequest<Full<Bytes>>;

/// A response: in one piece, or a file sent as it is read.
pub(crate) type ResponseBody = Either<Full<Bytes>, Channel<Bytes, std::io::Error>>;

/// How long a device that connects may take to finish the TLS handshake.
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
/// Handshakes in progress at once; more connections wait.
const MAX_HANDSHAKES: usize = 256;
/// Connections without a certificate (ticket downloads) at once: anyone
/// may open one, so they have their own, small limit, apart from syncing.
const MAX_ANONYMOUS: usize = 16;
/// A downloader that takes no data for this long is dropped, connection
/// and all.
const STALLED_WRITE: Duration = Duration::from_secs(30);
/// Idle connections are pinged this often, and dropped when a ping is not
/// answered in [`KEEP_ALIVE_TIMEOUT`]: a peer that left the network, slept
/// or changed address is noticed instead of waited for.
const KEEP_ALIVE_INTERVAL: Duration = Duration::from_secs(20);
const KEEP_ALIVE_TIMEOUT: Duration = Duration::from_secs(10);

/// What the network needs to know about other devices. Implemented by the
/// app from the members of its libraries and the addresses it remembers.
pub trait Peers: Send + Sync + 'static {
    /// Credential of the open library. None disables sync.
    fn discovery_secret(&self) -> Option<DiscoverySecret>;
    /// After proof of the secret: allow unknown keys, refuse removed keys.
    fn allows(&self, key: &DeviceKey) -> bool;
    /// A known key to pin when dialing this peer. Incoming secret holders
    /// need not already be known.
    fn known_key(&self, peer: &PeerId) -> Option<DeviceKey>;
    /// Record a proven discovery key only if its library is still open
    /// and its key is not removed.
    fn remember_discovered(
        &self,
        secret: DiscoverySecret,
        key: DeviceKey,
        address: SocketAddr,
    ) -> bool;
    /// Addresses to try for a peer, the most likely first.
    fn addresses(&self, peer: &PeerId) -> Vec<SocketAddr>;
    /// The peer was reached at this address, or connected from it.
    fn remember_address(&self, peer: &PeerId, address: SocketAddr);
}

/// [`Peers`] in memory: for tests, and until the app keeps its own.
#[derive(Debug, Default)]
pub struct MemoryPeers {
    peers: Mutex<HashMap<PeerId, (DeviceKey, Vec<SocketAddr>)>>,
    secret: Mutex<Option<DiscoverySecret>>,
    removed: Mutex<std::collections::HashSet<DeviceKey>>,
}

impl MemoryPeers {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_secret(&self, secret: Option<DiscoverySecret>) {
        *lock(&self.secret) = secret;
    }

    pub fn trust(&self, key: DeviceKey, address: Option<SocketAddr>) {
        lock(&self.removed).remove(&key);
        let mut peers = lock(&self.peers);
        let entry = peers
            .entry(peer_id_of(&key))
            .or_insert_with(|| (key, Vec::new()));
        entry.0 = key;
        if let Some(address) = address {
            entry.1.retain(|known| *known != address);
            entry.1.insert(0, address);
        }
    }

    pub fn forget(&self, key: &DeviceKey) {
        lock(&self.removed).insert(*key);
        lock(&self.peers).remove(&peer_id_of(key));
    }
}

impl Peers for MemoryPeers {
    fn discovery_secret(&self) -> Option<DiscoverySecret> {
        *lock(&self.secret)
    }
    fn allows(&self, key: &DeviceKey) -> bool {
        !lock(&self.removed).contains(key)
    }
    fn known_key(&self, peer: &PeerId) -> Option<DeviceKey> {
        lock(&self.peers).get(peer).map(|(key, _)| *key)
    }
    fn remember_discovered(
        &self,
        secret: DiscoverySecret,
        key: DeviceKey,
        address: SocketAddr,
    ) -> bool {
        if self.discovery_secret() != Some(secret) || !self.allows(&key) {
            return false;
        }
        self.trust(key, Some(address));
        true
    }

    fn addresses(&self, peer: &PeerId) -> Vec<SocketAddr> {
        lock(&self.peers)
            .get(peer)
            .map(|(_, addresses)| addresses.clone())
            .unwrap_or_default()
    }

    fn remember_address(&self, peer: &PeerId, address: SocketAddr) {
        if let Some((_, addresses)) = lock(&self.peers).get_mut(peer) {
            addresses.retain(|known| *known != address);
            addresses.insert(0, address);
        }
    }
}

#[derive(Debug, Clone)]
pub struct LanConfig {
    pub connect_timeout: Duration,
    pub request_timeout: Duration,
}

impl Default for LanConfig {
    fn default() -> Self {
        Self {
            connect_timeout: Duration::from_secs(3),
            request_timeout: Duration::from_secs(60),
        }
    }
}

#[derive(Debug)]
pub enum LanError {
    Bind(std::io::Error),
}

impl fmt::Display for LanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Bind(error) => write!(f, "cannot listen for other devices: {error}"),
        }
    }
}

impl std::error::Error for LanError {}

/// The network of this device on the local network.
pub struct LanNetwork {
    inner: Arc<Inner>,
    server: JoinHandle<()>,
}

impl Drop for LanNetwork {
    fn drop(&mut self) {
        self.server.abort();
    }
}

pub(crate) struct Inner {
    pub(crate) identity: Identity,
    pub(crate) peers: Arc<dyn Peers>,
    pub(crate) config: LanConfig,
    local_peer: PeerId,
    pub(crate) local_addr: SocketAddr,
    listeners: Mutex<HashMap<String, mpsc::Sender<Incoming>>>,
    /// Open outgoing connections, with the key they were made to.
    connections: Mutex<HashMap<PeerId, (DeviceKey, DiscoverySecret, Sender)>>,
    /// Open sync connections per peer, both directions.
    open: Mutex<HashMap<PeerId, usize>>,
    reachable: watch::Sender<BTreeSet<PeerId>>,
    handshakes: Arc<Semaphore>,
    anonymous: Arc<Semaphore>,
    pub(crate) pairing: crate::pairing::Host,
    /// The tickets this device gave out, to send files to their holders.
    pub(crate) tickets: std::sync::RwLock<Option<Arc<dyn crate::files::Tickets>>>,
}

impl LanNetwork {
    /// Listen on all interfaces, on a free port the OS gives
    /// ([`LanNetwork::local_addr`]): nothing above the network chooses one.
    pub async fn start(
        identity: Identity,
        peers: Arc<dyn Peers>,
        config: LanConfig,
    ) -> Result<Self, LanError> {
        let listener = TcpListener::bind((Ipv4Addr::UNSPECIFIED, 0))
            .await
            .map_err(LanError::Bind)?;
        let local_addr = listener.local_addr().map_err(LanError::Bind)?;
        let inner = Arc::new(Inner {
            local_peer: identity.peer_id(),
            identity,
            peers,
            config,
            local_addr,
            listeners: Mutex::new(HashMap::new()),
            connections: Mutex::new(HashMap::new()),
            open: Mutex::new(HashMap::new()),
            reachable: watch::Sender::new(BTreeSet::new()),
            handshakes: Arc::new(Semaphore::new(MAX_HANDSHAKES)),
            anonymous: Arc::new(Semaphore::new(MAX_ANONYMOUS)),
            pairing: crate::pairing::Host::default(),
            tickets: std::sync::RwLock::new(None),
        });
        let server = tokio::spawn(Inner::serve(Arc::clone(&inner), listener));
        Ok(Self { inner, server })
    }

    /// The address this device listens on (all interfaces, so the IP is
    /// unspecified; the port is the useful part).
    pub fn local_addr(&self) -> SocketAddr {
        self.inner.local_addr
    }

    pub fn identity(&self) -> &Identity {
        &self.inner.identity
    }

    /// Read only the server's authenticated identity; never disclose ours.
    pub(crate) async fn probe(
        &self,
        address: SocketAddr,
        secret: DiscoverySecret,
    ) -> Option<DeviceKey> {
        let (_, _, key) = tokio::time::timeout(
            self.inner.config.connect_timeout,
            self.inner.authenticate_server(address, secret),
        )
        .await
        .ok()??;
        Some(key)
    }

    pub(crate) fn inner(&self) -> &Arc<Inner> {
        &self.inner
    }
}

impl Network for LanNetwork {
    fn local_peer(&self) -> &PeerId {
        &self.inner.local_peer
    }

    fn peers(&self) -> watch::Receiver<BTreeSet<PeerId>> {
        self.inner.reachable.subscribe()
    }

    async fn request(
        &self,
        peer: &PeerId,
        protocol: Protocol,
        payload: Vec<u8>,
    ) -> Result<Vec<u8>, NetworkError> {
        let request = Request::builder()
            .method(Method::POST)
            .uri(format!("/p/{}", protocol.0))
            .header(PORT_HEADER, self.inner.local_addr.port())
            .body(Full::new(Bytes::from(payload)))
            .expect("a valid request");
        let (status, body) = self.inner.exchange(peer, request).await?;
        match status {
            StatusCode::OK => Ok(body),
            StatusCode::NOT_FOUND => Err(NetworkError::NoHandler {
                peer: peer.clone(),
                protocol,
            }),
            // The peer no longer trusts this device.
            StatusCode::FORBIDDEN => Err(NetworkError::Unreachable(peer.clone())),
            _ => Err(NetworkError::Timeout(peer.clone())),
        }
    }

    async fn ping(&self, peer: &PeerId) -> Result<Duration, NetworkError> {
        let started = Instant::now();
        let request = Request::builder()
            .method(Method::GET)
            .uri("/ping")
            .header(PORT_HEADER, self.inner.local_addr.port())
            .body(Full::new(Bytes::new()))
            .expect("a valid request");
        let (status, _) = self.inner.exchange(peer, request).await?;
        if status == StatusCode::OK {
            Ok(started.elapsed())
        } else {
            Err(NetworkError::Timeout(peer.clone()))
        }
    }

    fn listen(&self, protocol: Protocol) -> mpsc::Receiver<Incoming> {
        let (sender, receiver) = mpsc::channel(64);
        lock(&self.inner.listeners).insert(protocol.0.to_owned(), sender);
        receiver
    }
}

impl Inner {
    // ---- Client side ----------------------------------------------------

    /// Send a request and read the whole response, within the request
    /// timeout. A connection that fails or times out is dropped, so that the
    /// next request connects again (the peer may have moved).
    async fn exchange(
        self: &Arc<Self>,
        peer: &PeerId,
        request: Request<Full<Bytes>>,
    ) -> Result<(StatusCode, Vec<u8>), NetworkError> {
        let mut sender = self.connection(peer).await?;
        let exchange = async {
            let response = sender.send_request(request).await.ok()?;
            let status = response.status();
            let body = read_body(response.into_body()).await?;
            Some((status, body))
        };
        match tokio::time::timeout(self.config.request_timeout, exchange).await {
            Ok(Some((status, body))) => {
                if status == StatusCode::FORBIDDEN {
                    lock(&self.connections).remove(peer);
                }
                Ok((status, body))
            }
            Ok(None) | Err(_) => {
                lock(&self.connections).remove(peer);
                Err(NetworkError::Timeout(peer.clone()))
            }
        }
    }

    /// An open connection to a trusted peer, made if needed. A cached
    /// connection is reused only while its key is still trusted.
    async fn connection(self: &Arc<Self>, peer: &PeerId) -> Result<Sender, NetworkError> {
        let secret = self
            .peers
            .discovery_secret()
            .ok_or_else(|| NetworkError::Unreachable(peer.clone()))?;
        let trusted = self.peers.known_key(peer);
        let cached = lock(&self.connections).get(peer).cloned();
        if let Some((key, credential, mut sender)) = cached {
            if Some(key) == trusted
                && credential == secret
                && self.peers.allows(&key)
                && sender.ready().await.is_ok()
            {
                return Ok(sender);
            }
            lock(&self.connections).remove(peer);
        }
        let key = trusted.ok_or_else(|| NetworkError::Unreachable(peer.clone()))?;
        for address in self.peers.addresses(peer) {
            let attempt = tokio::time::timeout(
                self.config.connect_timeout,
                self.connect(peer, address, key, secret),
            );
            if let Ok(Some(sender)) = attempt.await {
                self.peers.remember_address(peer, address);
                lock(&self.connections).insert(peer.clone(), (key, secret, sender.clone()));
                return Ok(sender);
            }
        }
        Err(NetworkError::Unreachable(peer.clone()))
    }

    async fn connect(
        self: &Arc<Self>,
        peer: &PeerId,
        address: SocketAddr,
        expected: DeviceKey,
        secret: DiscoverySecret,
    ) -> Option<Sender> {
        let (mut tls, exporter, key) = self.authenticate_server(address, secret).await?;
        if key != expected
            || !self.peers.allows(&key)
            || self.peers.discovery_secret() != Some(secret)
        {
            return None;
        }
        crate::auth::send_identity(&mut tls, &self.identity, &exporter, false).await?;
        let (sender, connection) = hyper::client::conn::http2::Builder::new(TokioExecutor::new())
            .timer(TokioTimer::new())
            // Files are large: let the window grow with the link.
            .adaptive_window(true)
            .keep_alive_interval(KEEP_ALIVE_INTERVAL)
            .keep_alive_timeout(KEEP_ALIVE_TIMEOUT)
            .keep_alive_while_idle(true)
            .handshake(TokioIo::new(tls))
            .await
            .ok()?;
        let this = Arc::clone(self);
        let peer = peer.clone();
        this.opened(&peer);
        tokio::spawn(async move {
            let _ = connection.await;
            this.closed(&peer);
        });
        Some(sender)
    }

    async fn authenticate_server(
        &self,
        address: SocketAddr,
        secret: DiscoverySecret,
    ) -> Option<(
        tokio_rustls::client::TlsStream<TcpStream>,
        [u8; 32],
        DeviceKey,
    )> {
        let tcp = TcpStream::connect(address).await.ok()?;
        tcp.set_nodelay(true).ok()?;
        let config = tls::client_config(ALPN_SYNC).ok()?;
        let mut stream = TlsConnector::from(Arc::new(config))
            .connect(tls::server_name(), tcp)
            .await
            .ok()?;
        let connection = stream.get_ref().1;
        if connection.alpn_protocol() != Some(ALPN_SYNC) {
            return None;
        }
        let exporter = connection
            .export_keying_material([0; 32], crate::auth::EXPORTER, None)
            .ok()?;
        crate::auth::membership(&mut stream, secret, &exporter, false).await?;
        let key = crate::auth::receive_identity(&mut stream, &exporter, true).await?;
        Some((stream, exporter, key))
    }

    // ---- Server side ----------------------------------------------------

    async fn serve(self: Arc<Self>, listener: TcpListener) {
        const PROBE_INTERVAL: Duration = Duration::from_secs(30);
        let port = self.local_addr.port();
        let mut listener = Some(listener);
        let mut probe = tokio::time::interval(PROBE_INTERVAL);
        probe.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        probe.reset();

        loop {
            if let Some(listener) = &listener {
                tokio::select! {
                    // A tick cancels both the permit wait and the accept,
                    // releasing any permit already acquired.
                    accepted = async {
                        let permit = Arc::clone(&self.handshakes).acquire_owned().await.ok()?;
                        Some(listener.accept().await.map(|(tcp, remote)| (tcp, remote, permit)))
                    } => match accepted {
                        Some(Ok((tcp, remote, permit))) => {
                            let this = Arc::clone(&self);
                            tokio::spawn(async move { this.accept(tcp, remote, permit).await });
                            continue;
                        }
                        Some(Err(_)) => tokio::time::sleep(Duration::from_millis(100)).await,
                        None => return,
                    },
                    _ = probe.tick() => {}
                }

                // Only a refusal means the listener is gone. A success is
                // dropped at once (TLS sees EOF and releases its permit); a
                // timeout (full backlog) or a local error (no free file
                // descriptor) says nothing about the listener.
                let connect = TcpStream::connect((Ipv4Addr::LOCALHOST, port));
                match tokio::time::timeout(Duration::from_secs(2), connect).await {
                    Ok(Err(error)) if error.kind() == std::io::ErrorKind::ConnectionRefused => {}
                    _ => continue,
                }
            } else {
                probe.tick().await;
            }

            // Close the old socket before binding in case it still owns the port.
            drop(listener.take());
            match TcpListener::bind((Ipv4Addr::UNSPECIFIED, port)).await {
                Ok(rebound) => {
                    log::info!("rebound LAN listener on port {port}");
                    listener = Some(rebound);
                }
                Err(error) => log::warn!("cannot rebind LAN listener on port {port}: {error}"),
            }
        }
    }

    async fn accept(
        self: Arc<Self>,
        tcp: TcpStream,
        remote: SocketAddr,
        permit: tokio::sync::OwnedSemaphorePermit,
    ) {
        let _ = tcp.set_nodelay(true);
        let Ok(config) = tls::server_config() else {
            return;
        };
        let acceptor = TlsAcceptor::from(Arc::new(config));
        let handshake = tokio::time::timeout(HANDSHAKE_TIMEOUT, acceptor.accept(tcp)).await;
        let Ok(Ok(mut tls)) = handshake else {
            return;
        };
        let (_, connection) = tls.get_ref();
        let alpn = connection.alpn_protocol().map(<[u8]>::to_vec);
        match alpn.as_deref() {
            Some(ALPN_SYNC) => {
                let Some(secret) = self.peers.discovery_secret() else {
                    return;
                };
                let Ok(exporter) =
                    connection.export_keying_material([0; 32], crate::auth::EXPORTER, None)
                else {
                    return;
                };
                let authenticate = async {
                    crate::auth::membership(&mut tls, secret, &exporter, true).await?;
                    crate::auth::send_identity(&mut tls, &self.identity, &exporter, true).await?;
                    crate::auth::receive_identity(&mut tls, &exporter, false).await
                };
                let Ok(Some(key)) = tokio::time::timeout(HANDSHAKE_TIMEOUT, authenticate).await
                else {
                    return;
                };
                drop(permit);
                self.serve_sync(tls, key, secret, remote.ip()).await;
            }
            Some(ALPN_PAIR) => crate::pairing::serve(self, tls, remote).await,
            Some(tls::ALPN_HTTP1) | None => {
                drop(permit);
                self.serve_tickets(tls).await;
            }
            _ => {}
        }
    }

    /// A connection for ticket downloads: anyone may open one, and it
    /// reaches nothing but `GET /t/<token>/<blob>`. HTTP/1.1, one request
    /// per connection, its headers within a few seconds; a file stops when
    /// the other side stops reading ([`crate::files`]); a few such
    /// connections at once, the others are closed.
    async fn serve_tickets(self: Arc<Self>, tls: tokio_rustls::server::TlsStream<TcpStream>) {
        let Ok(_slot) = Arc::clone(&self.anonymous).try_acquire_owned() else {
            return;
        };
        let this = Arc::clone(&self);
        let service = service_fn(move |request| {
            let tickets = this
                .tickets
                .read()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .clone();
            async move { Ok::<_, Infallible>(crate::files::serve(tickets, request).await) }
        });
        let _ = hyper::server::conn::http1::Builder::new()
            .timer(TokioTimer::new())
            .header_read_timeout(HANDSHAKE_TIMEOUT)
            .keep_alive(false)
            .serve_connection(
                TokioIo::new(crate::deadline::WriteDeadline::new(tls, STALLED_WRITE)),
                service,
            )
            .await;
    }

    async fn serve_sync(
        self: Arc<Self>,
        tls: tokio_rustls::server::TlsStream<TcpStream>,
        key: DeviceKey,
        secret: DiscoverySecret,
        remote: IpAddr,
    ) {
        let peer = peer_id_of(&key);
        if !self.peers.allows(&key) || self.peers.discovery_secret() != Some(secret) {
            return;
        }
        self.opened(&peer);
        let this = Arc::clone(&self);
        let caller = peer.clone();
        let service = service_fn(move |request| {
            let this = Arc::clone(&this);
            let caller = caller.clone();
            async move { Ok::<_, Infallible>(this.handle(&caller, key, secret, remote, request).await) }
        });
        let _ = hyper::server::conn::http2::Builder::new(TokioExecutor::new())
            .timer(TokioTimer::new())
            .adaptive_window(true)
            .keep_alive_interval(KEEP_ALIVE_INTERVAL)
            .keep_alive_timeout(KEEP_ALIVE_TIMEOUT)
            .serve_connection(TokioIo::new(tls), service)
            .await;
        self.closed(&peer);
    }

    async fn handle(
        &self,
        peer: &PeerId,
        key: DeviceKey,
        secret: DiscoverySecret,
        remote: IpAddr,
        request: Request<Body>,
    ) -> Response<ResponseBody> {
        // Trust is checked on every request, not only when the connection
        // opened: a device removed from the library is refused at once.
        if !self.peers.allows(&key) || self.peers.discovery_secret() != Some(secret) {
            return status(StatusCode::FORBIDDEN);
        }
        if self.peers.known_key(peer) == Some(key)
            && let Some(port) = request
                .headers()
                .get(PORT_HEADER)
                .and_then(|value| value.to_str().ok())
                .and_then(|value| value.parse::<u16>().ok())
        {
            self.peers
                .remember_address(peer, SocketAddr::new(remote, port));
        }
        let path = request.uri().path().to_owned();
        if path == "/ping" {
            return status(StatusCode::OK);
        }
        let Some(protocol) = path.strip_prefix("/p/") else {
            return status(StatusCode::NOT_FOUND);
        };
        let Some(listener) = lock(&self.listeners).get(protocol).cloned() else {
            return status(StatusCode::NOT_FOUND);
        };
        let Some(payload) = read_body(request.into_body()).await else {
            return status(StatusCode::BAD_REQUEST);
        };
        let (reply, response) = oneshot::channel();
        if listener
            .send(Incoming::new(peer.clone(), payload, reply))
            .await
            .is_err()
        {
            return status(StatusCode::NOT_FOUND);
        }
        match response.await {
            Ok(body) => Response::new(Either::Left(Full::new(Bytes::from(body)))),
            Err(_) => status(StatusCode::SERVICE_UNAVAILABLE),
        }
    }

    // ---- Reachable peers ------------------------------------------------

    fn opened(&self, peer: &PeerId) {
        let mut open = lock(&self.open);
        *open.entry(peer.clone()).or_default() += 1;
        self.reachable.send_modify(|peers| {
            peers.insert(peer.clone());
        });
    }

    fn closed(&self, peer: &PeerId) {
        let mut open = lock(&self.open);
        let count = open.entry(peer.clone()).or_default();
        *count = count.saturating_sub(1);
        if *count == 0 {
            open.remove(peer);
            self.reachable.send_modify(|peers| {
                peers.remove(peer);
            });
        }
    }
}

pub(crate) fn status(code: StatusCode) -> Response<ResponseBody> {
    let mut response = Response::new(Either::Left(Full::new(Bytes::new())));
    *response.status_mut() = code;
    response
}

async fn read_body(body: Body) -> Option<Vec<u8>> {
    let collected = Limited::new(body, MAX_BODY).collect().await.ok()?;
    Some(collected.to_bytes().to_vec())
}

pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}
