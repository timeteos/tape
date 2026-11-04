//! The desktop downloader: a plain HTTPS client, a few files at a time,
//! run by the app and gone with it (ADR 0005, section 2).
//!
//! It accepts any server certificate (ADR 0005, section 6: the file is
//! checked against its hash afterwards, so an impersonator cannot make the
//! device keep a wrong file); the connection is still encrypted.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use bytes::Bytes;
use http::{Request, StatusCode, Uri};
use http_body_util::{BodyExt, Empty};
use hyper_util::rt::TokioIo;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{WebPkiSupportedAlgorithms, verify_tls13_signature};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{ClientConfig, DigitallySignedStruct, SignatureScheme};
use tape_core::ops::BlobId;
use tokio::io::AsyncWriteExt;
use tokio::net::TcpStream;
use tokio::runtime::Handle;
use tokio::sync::{Semaphore, watch};
use tokio::task::AbortHandle;
use tokio_rustls::TlsConnector;

use crate::{Downloader, Event, EventSender, Job, Progress};

/// Files downloaded at once.
pub const PARALLEL: usize = 3;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
/// A download that receives nothing for this long fails.
pub const IDLE_TIMEOUT: Duration = Duration::from_secs(30);

pub struct DesktopDownloader {
    shared: Arc<Shared>,
    runtime: Handle,
}

struct Shared {
    events: EventSender,
    /// The jobs waiting for their turn or running. Whoever removes a job
    /// from here sends its one event.
    jobs: Mutex<HashMap<BlobId, Running>>,
    turns: Semaphore,
    progress: watch::Sender<Progress>,
    tls: Arc<ClientConfig>,
}

struct Running {
    destination: std::path::PathBuf,
    task: AbortHandle,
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
            }),
            runtime: Handle::current(),
        }
    }
}

impl Downloader for DesktopDownloader {
    fn submit(&self, jobs: Vec<Job>) {
        // Locked while spawning, so that a job is in the map before its
        // task can end.
        let mut running = lock(&self.shared.jobs);
        for job in jobs {
            if running.contains_key(&job.id) {
                continue;
            }
            let id = job.id;
            let destination = job.destination.clone();
            let task = self
                .runtime
                .spawn(run(Arc::clone(&self.shared), job))
                .abort_handle();
            running.insert(id, Running { destination, task });
        }
    }

    fn cancel(&self, ids: &[BlobId]) {
        for id in ids {
            let Some(job) = lock(&self.shared.jobs).remove(id) else {
                continue;
            };
            job.task.abort();
            let _ = std::fs::remove_file(&job.destination);
            self.shared.progress.send_modify(|progress| {
                progress.remove(id);
            });
            let _ = self.shared.events.send(Event::Failed {
                id: *id,
                reason: "cancelled".to_owned(),
            });
        }
    }

    fn active(&self) -> Vec<BlobId> {
        lock(&self.shared.jobs).keys().copied().collect()
    }

    fn progress(&self) -> Option<watch::Receiver<Progress>> {
        Some(self.shared.progress.subscribe())
    }
}

async fn run(shared: Arc<Shared>, job: Job) {
    let result = match shared.turns.acquire().await {
        Ok(_turn) => fetch(&shared, &job).await,
        Err(_) => Err("the downloader stopped".to_owned()),
    };
    if result.is_err() {
        let _ = tokio::fs::remove_file(&job.destination).await;
    }
    shared.progress.send_modify(|progress| {
        progress.remove(&job.id);
    });
    // Cancelled meanwhile: `cancel` sent the event.
    if lock(&shared.jobs).remove(&job.id).is_none() {
        return;
    }
    let event = match result {
        Ok(()) => Event::Finished(job.id),
        Err(reason) => Event::Failed { id: job.id, reason },
    };
    let _ = shared.events.send(event);
}

/// Download `job.url` into `job.destination`, all of it.
async fn fetch(shared: &Shared, job: &Job) -> Result<(), String> {
    let uri: Uri = job
        .url
        .parse()
        .map_err(|_| format!("not a URL: {}", job.url))?;
    if uri.scheme_str() != Some("https") {
        return Err(format!("not an https URL: {}", job.url));
    }
    let authority = uri
        .authority()
        .ok_or_else(|| format!("no address in {}", job.url))?
        .clone();
    let path = uri
        .path_and_query()
        .map(|path| path.as_str().to_owned())
        .unwrap_or_else(|| "/".to_owned());

    let tcp = tokio::time::timeout(CONNECT_TIMEOUT, TcpStream::connect(authority.as_str()))
        .await
        .map_err(|_| format!("{authority} did not answer"))?
        .map_err(|error| format!("cannot reach {authority}: {error}"))?;
    let _ = tcp.set_nodelay(true);
    let name = ServerName::try_from(authority.host().to_owned())
        .map_err(|_| format!("not a host: {}", authority.host()))?;
    let tls = tokio::time::timeout(
        CONNECT_TIMEOUT,
        TlsConnector::from(Arc::clone(&shared.tls)).connect(name, tcp),
    )
    .await
    .map_err(|_| format!("{authority} did not finish the handshake"))?
    .map_err(|error| format!("TLS with {authority}: {error}"))?;
    let (mut sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(tls))
        .await
        .map_err(|error| format!("HTTP with {authority}: {error}"))?;
    tokio::spawn(connection);

    let request = Request::get(path)
        .header(http::header::HOST, authority.as_str())
        .body(Empty::<Bytes>::new())
        .map_err(|error| error.to_string())?;
    let response = tokio::time::timeout(IDLE_TIMEOUT, sender.send_request(request))
        .await
        .map_err(|_| format!("{authority} did not answer"))?
        .map_err(|error| format!("{authority}: {error}"))?;
    match response.status() {
        StatusCode::OK => {}
        StatusCode::NOT_FOUND => {
            return Err("the device does not have the file, or the ticket is not valid".to_owned());
        }
        status => return Err(format!("{authority} answered {status}")),
    }

    let mut file = create(&job.destination).await?;
    let mut body = response.into_body();
    let mut received: u64 = 0;
    loop {
        let frame = tokio::time::timeout(IDLE_TIMEOUT, body.frame())
            .await
            .map_err(|_| format!("nothing received from {authority} for {IDLE_TIMEOUT:?}"))?;
        let Some(frame) = frame else {
            break;
        };
        let frame = frame.map_err(|error| format!("{authority}: {error}"))?;
        let Ok(data) = frame.into_data() else {
            continue;
        };
        received += data.len() as u64;
        if received > job.size {
            return Err("the file is larger than expected".to_owned());
        }
        file.write_all(&data)
            .await
            .map_err(|error| format!("cannot write {}: {error}", job.destination.display()))?;
        shared.progress.send_modify(|progress| {
            progress.insert(job.id, received);
        });
    }
    file.flush()
        .await
        .map_err(|error| format!("cannot write {}: {error}", job.destination.display()))?;
    if received < job.size {
        return Err(format!(
            "the transfer stopped after {received} of {} bytes",
            job.size
        ));
    }
    Ok(())
}

async fn create(path: &Path) -> Result<tokio::fs::File, String> {
    if let Some(folder) = path.parent() {
        tokio::fs::create_dir_all(folder)
            .await
            .map_err(|error| format!("cannot make {}: {error}", folder.display()))?;
    }
    tokio::fs::File::create(path)
        .await
        .map_err(|error| format!("cannot write {}: {error}", path.display()))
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
