//! The desktop downloader: a plain HTTPS client, a few files at a time,
//! run by the app and gone with it (ADR 0005, section 2).
//!
//! It accepts any server certificate (ADR 0005, section 6: the file is
//! checked against its hash afterwards, so an impersonator cannot make the
//! device keep a wrong file); the connection is still encrypted.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use bytes::Bytes;
use http::{Request, StatusCode, Uri, uri::Authority};
use http_body_util::{BodyExt, Empty};
use hyper::client::conn::http1::SendRequest;
use hyper_util::rt::TokioIo;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{WebPkiSupportedAlgorithms, verify_tls13_signature};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{ClientConfig, DigitallySignedStruct, SignatureScheme};
use tape_core::ops::BlobId;
use tokio::io::{AsyncWriteExt, BufWriter};
use tokio::net::TcpStream;
use tokio::runtime::Handle;
use tokio::sync::{Semaphore, watch};
use tokio_rustls::TlsConnector;

use crate::{Downloader, Event, EventSender, Failure, Job, Progress};

/// Files downloaded at once.
pub const PARALLEL: usize = 8;
const POOL_IDLE: Duration = Duration::from_secs(3);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
/// A download that receives nothing for this long fails.
pub const IDLE_TIMEOUT: Duration = Duration::from_secs(30);
/// A job's bytes are reported at most this often.
const PROGRESS_EVERY: Duration = Duration::from_millis(250);

pub struct DesktopDownloader {
    shared: Arc<Shared>,
    runtime: Handle,
}

struct Shared {
    events: EventSender,
    /// The jobs waiting for their turn or running, until they have stopped
    /// touching their file. A job leaves the map and sends its one event
    /// under this lock.
    jobs: Mutex<HashMap<BlobId, Running>>,
    turns: Semaphore,
    progress: watch::Sender<Progress>,
    tls: Arc<ClientConfig>,
    idle: Mutex<Vec<IdleConnection>>,
}

struct IdleConnection {
    authority: Authority,
    sender: SendRequest<Empty<Bytes>>,
    since: Instant,
}

struct Running {
    /// Set to stop the job: it stops at its next network wait or between
    /// two writes, never in the middle of a file operation.
    stop: watch::Sender<bool>,
}

impl DesktopDownloader {
    /// Must be called within a Tokio runtime, which runs the downloads.
    pub fn new(events: EventSender) -> Self {
        Self {
            shared: Arc::new(Shared {
                events,
                jobs: Mutex::new(HashMap::new()),
                turns: Semaphore::new(PARALLEL),
                progress: watch::Sender::new(Progress::new()),
                tls: Arc::new(client_config()),
                idle: Mutex::new(Vec::new()),
            }),
            runtime: Handle::current(),
        }
    }
}

impl Downloader for DesktopDownloader {
    fn submit(&self, jobs: Vec<Job>) {
        let mut running = lock(&self.shared.jobs);
        for job in jobs {
            if running.contains_key(&job.id) {
                continue;
            }
            let (stop, stopped) = watch::channel(false);
            running.insert(job.id, Running { stop });
            self.runtime
                .spawn(run(Arc::clone(&self.shared), job, stopped));
        }
    }

    /// The jobs stop by themselves: each deletes its file, then sends its
    /// `Failed` event.
    fn cancel(&self, ids: &[BlobId]) {
        let running = lock(&self.shared.jobs);
        for id in ids {
            if let Some(job) = running.get(id) {
                job.stop.send_replace(true);
            }
        }
    }

    fn active(&self) -> Option<Vec<BlobId>> {
        Some(lock(&self.shared.jobs).keys().copied().collect())
    }

    fn progress(&self) -> Option<watch::Receiver<Progress>> {
        Some(self.shared.progress.subscribe())
    }
}

async fn run(shared: Arc<Shared>, job: Job, mut stopped: watch::Receiver<bool>) {
    let result = async {
        let _turn = or_stop(&mut stopped, shared.turns.acquire())
            .await?
            .map_err(|_| Failure::Cancelled)?;
        fetch(&shared, &job, &mut stopped).await
    }
    .await;
    if result.is_err() {
        let _ = tokio::fs::remove_file(&job.destination).await;
    }
    shared.progress.send_modify(|progress| {
        progress.remove(&job.id);
    });
    let event = match result {
        Ok(()) => Event::Finished(job.id),
        Err(failure) => Event::Failed {
            id: job.id,
            failure,
        },
    };
    let mut jobs = lock(&shared.jobs);
    jobs.remove(&job.id);
    let _ = shared.events.send(event);
}

/// `future`, unless the job is stopped first.
async fn or_stop<T>(
    stopped: &mut watch::Receiver<bool>,
    future: impl std::future::Future<Output = T>,
) -> Result<T, Failure> {
    tokio::select! {
        biased;
        _ = stopped.wait_for(|stop| *stop) => Err(Failure::Cancelled),
        value = future => Ok(value),
    }
}

/// Download `job.url` into `job.destination`, all of it. A network, HTTP or
/// size problem is the peer's; creating or writing the file is this
/// device's.
async fn fetch(
    shared: &Shared,
    job: &Job,
    stopped: &mut watch::Receiver<bool>,
) -> Result<(), Failure> {
    let peer = Failure::Peer;
    let uri: Uri = job
        .url
        .parse()
        .map_err(|_| peer(format!("not a URL: {}", job.url)))?;
    if uri.scheme_str() != Some("https") {
        return Err(peer(format!("not an https URL: {}", job.url)));
    }
    let authority = uri
        .authority()
        .ok_or_else(|| peer(format!("no address in {}", job.url)))?
        .clone();
    let path = uri
        .path_and_query()
        .map(|path| path.as_str().to_owned())
        .unwrap_or_else(|| "/".to_owned());

    let cached = {
        let mut idle = lock(&shared.idle);
        idle.retain(|entry| entry.since.elapsed() < POOL_IDLE && !entry.sender.is_closed());
        idle.iter()
            .rposition(|entry| entry.authority == authority)
            .map(|index| idle.swap_remove(index).sender)
    };
    let (sender, response) = if let Some(mut sender) = cached {
        match get(&mut sender, &authority, &path, stopped).await {
            Ok(response) => (sender, response),
            Err(Failure::Peer(_)) => {
                // A server can close an idle connection just as we reuse it.
                // No file has been opened yet, so retry this GET once.
                let mut sender = connect(shared, &authority, stopped).await?;
                let response = get(&mut sender, &authority, &path, stopped).await?;
                (sender, response)
            }
            Err(error) => return Err(error),
        }
    } else {
        let mut sender = connect(shared, &authority, stopped).await?;
        let response = get(&mut sender, &authority, &path, stopped).await?;
        (sender, response)
    };
    match response.status() {
        StatusCode::OK => {}
        StatusCode::NOT_FOUND => {
            return Err(peer(
                "the device does not have the file, or the ticket is not valid".to_owned(),
            ));
        }
        status => return Err(peer(format!("{authority} answered {status}"))),
    }

    let mut file = create(&job.destination).await?;
    let mut body = response.into_body();
    let mut received: u64 = 0;
    let mut reported = Instant::now();
    loop {
        let frame = or_stop(stopped, tokio::time::timeout(IDLE_TIMEOUT, body.frame()))
            .await?
            .map_err(|_| {
                peer(format!(
                    "nothing received from {authority} for {IDLE_TIMEOUT:?}"
                ))
            })?;
        let Some(frame) = frame else {
            break;
        };
        let frame = frame.map_err(|error| peer(format!("{authority}: {error}")))?;
        let Ok(data) = frame.into_data() else {
            continue;
        };
        received += data.len() as u64;
        if received > job.size {
            return Err(peer("the file is larger than expected".to_owned()));
        }
        file.write_all(&data)
            .await
            .map_err(|error| local(&job.destination, error))?;
        if reported.elapsed() >= PROGRESS_EVERY {
            reported = Instant::now();
            shared.progress.send_modify(|progress| {
                progress.insert(job.id, received);
            });
        }
    }
    file.flush()
        .await
        .map_err(|error| local(&job.destination, error))?;
    if received < job.size {
        return Err(peer(format!(
            "the transfer stopped after {received} of {} bytes",
            job.size
        )));
    }
    if !sender.is_closed() {
        let mut idle = lock(&shared.idle);
        if idle.len() == PARALLEL {
            idle.remove(0);
        }
        idle.push(IdleConnection {
            authority,
            sender,
            since: Instant::now(),
        });
    }
    Ok(())
}

async fn connect(
    shared: &Shared,
    authority: &Authority,
    stopped: &mut watch::Receiver<bool>,
) -> Result<SendRequest<Empty<Bytes>>, Failure> {
    let peer = Failure::Peer;
    let tcp = or_stop(
        stopped,
        tokio::time::timeout(CONNECT_TIMEOUT, TcpStream::connect(authority.as_str())),
    )
    .await?
    .map_err(|_| peer(format!("{authority} did not answer")))?
    .map_err(|error| peer(format!("cannot reach {authority}: {error}")))?;
    let _ = tcp.set_nodelay(true);
    let name = server_name(authority.host()).map_err(peer)?;
    let tls = or_stop(
        stopped,
        tokio::time::timeout(
            CONNECT_TIMEOUT,
            TlsConnector::from(Arc::clone(&shared.tls)).connect(name, tcp),
        ),
    )
    .await?
    .map_err(|_| peer(format!("{authority} did not finish the handshake")))?
    .map_err(|error| peer(format!("TLS with {authority}: {error}")))?;
    let (sender, connection) = or_stop(
        stopped,
        hyper::client::conn::http1::handshake(TokioIo::new(tls)),
    )
    .await?
    .map_err(|error| peer(format!("HTTP with {authority}: {error}")))?;
    tokio::spawn(connection);

    Ok(sender)
}

async fn get(
    sender: &mut SendRequest<Empty<Bytes>>,
    authority: &Authority,
    path: &str,
    stopped: &mut watch::Receiver<bool>,
) -> Result<hyper::Response<hyper::body::Incoming>, Failure> {
    let request = Request::get(path)
        .header(http::header::HOST, authority.as_str())
        .body(Empty::<Bytes>::new())
        .map_err(|error| Failure::Peer(error.to_string()))?;
    or_stop(
        stopped,
        tokio::time::timeout(IDLE_TIMEOUT, async {
            sender.ready().await?;
            sender.send_request(request).await
        }),
    )
    .await?
    .map_err(|_| Failure::Peer(format!("{authority} did not answer")))?
    .map_err(|error| Failure::Peer(format!("{authority}: {error}")))
}

/// The TLS server name of a URL's host: an IPv6 address comes in brackets
/// in a URL, not in a server name.
fn server_name(host: &str) -> Result<ServerName<'static>, String> {
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    match bare.parse::<std::net::IpAddr>() {
        Ok(ip) => Ok(ServerName::IpAddress(ip.into())),
        Err(_) => ServerName::try_from(bare.to_owned()).map_err(|_| format!("not a host: {host}")),
    }
}

/// Each write of a `tokio::fs::File` is a trip to a blocking thread: the
/// network's small frames are gathered into writes of this size (Tokio's
/// advice for file IO).
const WRITE_BUFFER: usize = 1024 * 1024;

async fn create(path: &Path) -> Result<BufWriter<tokio::fs::File>, Failure> {
    if let Some(folder) = path.parent() {
        tokio::fs::create_dir_all(folder)
            .await
            .map_err(|error| local(folder, error))?;
    }
    let file = tokio::fs::File::create(path)
        .await
        .map_err(|error| local(path, error))?;
    Ok(BufWriter::with_capacity(WRITE_BUFFER, file))
}

/// A failure to make or write `path`: this device's side, a full disk
/// told apart.
fn local(path: &Path, error: std::io::Error) -> Failure {
    match error.kind() {
        std::io::ErrorKind::StorageFull | std::io::ErrorKind::QuotaExceeded => Failure::NoSpace,
        _ => Failure::Local(format!("cannot write {}: {error}", path.display())),
    }
}

fn client_config() -> ClientConfig {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let verifier = Arc::new(AnyServer {
        algorithms: provider.signature_verification_algorithms,
    });
    let mut config = ClientConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])
        .expect("TLS 1.3 is supported")
        .dangerous()
        .with_custom_certificate_verifier(verifier)
        .with_no_client_auth();
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    config
}

/// Accepts any server certificate (see the module), but checks that the
/// server holds its key.
#[derive(Debug)]
struct AnyServer {
    algorithms: WebPkiSupportedAlgorithms,
}

impl ServerCertVerifier for AnyServer {
    fn verify_server_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _certificate: &CertificateDer<'_>,
        _signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Err(rustls::Error::General("only TLS 1.3 is used".to_owned()))
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls13_signature(message, certificate, signature, &self.algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.algorithms.supported_schemes()
    }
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
    fn hosts_become_server_names() {
        let ip =
            |text: &str| ServerName::IpAddress(text.parse::<std::net::IpAddr>().unwrap().into());
        assert_eq!(server_name("192.168.1.20").unwrap(), ip("192.168.1.20"));
        assert_eq!(server_name("[::1]").unwrap(), ip("::1"));
        assert_eq!(server_name("[fe80::1]").unwrap(), ip("fe80::1"));
        assert!(server_name("tape.local").is_ok());
        assert!(server_name("not a host").is_err());
    }
}
