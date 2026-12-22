//! A [`Network`] with one remote peer, over one authenticated byte stream.
//!
//! Both sides send requests at any time; numbered frames match each answer
//! with its request. A frame is a kind (1 byte), a request id (8 bytes), the
//! length of the protocol name (1 byte), the length of the payload (4 bytes),
//! then the name and the payload. Integers are big-endian.
//!
//! Each side has at most [`MAX_REQUESTS`] unanswered requests, which bounds
//! what the other side keeps in memory. More than that, like any malformed
//! frame, ends the session.
//!
//! The session closes when the last clone of [`SessionNetwork`] is dropped.
//! Answers already given are still sent, within [`CLOSE_TIMEOUT`]. Meanwhile
//! what the peer sends is read and discarded: TCP resets a connection closed
//! with unread bytes, and the peer could lose those answers.

use std::collections::{BTreeSet, HashMap};
use std::io;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use tape_network::{Incoming, MAX_MESSAGE_BYTES, Network, NetworkError, PeerId, Protocol};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::{Semaphore, mpsc, oneshot, watch};
use tokio::task::AbortHandle;
use tokio::time::{Instant, timeout};

use crate::Held;

/// Unanswered requests allowed in each direction.
const MAX_REQUESTS: usize = 16;
/// From the call to the full response, including any wait for a free slot.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(60);
/// How long nothing may leave for the peer. A poor Wi-Fi link that still
/// moves 10 kB/s takes 10 s between two writes.
const STALL_TIMEOUT: Duration = Duration::from_secs(30);
/// For the last answers to leave, and the peer to close too.
const CLOSE_TIMEOUT: Duration = Duration::from_secs(10);
const HEADER_BYTES: usize = 14;

#[derive(Clone)]
pub struct SessionNetwork {
    shared: Arc<Shared>,
    /// Dropping the last one closes the session (see [`Shared::closing`]).
    _open: Arc<watch::Sender<()>>,
}

struct Shared {
    local: PeerId,
    remote: PeerId,
    peers: watch::Sender<BTreeSet<PeerId>>,
    outbound: mpsc::Sender<Frame>,
    /// Slots for this device's own requests.
    slots: Arc<Semaphore>,
    /// Never receives a value, only the end of its sender.
    closing: watch::Receiver<()>,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    ended: bool,
    next_id: u64,
    listeners: HashMap<&'static str, mpsc::Sender<Incoming>>,
    /// This device's requests, waiting for their answer.
    pending: HashMap<u64, oneshot::Sender<Frame>>,
    /// The peer's requests, being answered.
    serving: HashMap<u64, AbortHandle>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
enum Kind {
    Request = 0,
    Ping = 1,
    /// The caller of a request stopped waiting.
    Cancel = 2,
    Response = 3,
    NoHandler = 4,
    /// The listener dropped the request.
    NoResponse = 5,
}

struct Frame {
    kind: Kind,
    id: u64,
    protocol: String,
    payload: Vec<u8>,
}

impl Frame {
    fn new(kind: Kind, id: u64) -> Self {
        Self {
            kind,
            id,
            protocol: String::new(),
            payload: Vec::new(),
        }
    }
}

impl SessionNetwork {
    /// Must be called within a Tokio runtime. `stream` must already be
    /// authenticated as `remote`.
    #[cfg(test)]
    fn new(
        stream: impl AsyncRead + AsyncWrite + Unpin + Send + 'static,
        local: PeerId,
        remote: PeerId,
    ) -> Self {
        Self::start(stream, local, remote, None, |_| ()).0
    }

    /// `held` keeps the connection's network up. It is dropped once the last
    /// answers have reached the peer, or the connection is lost.
    pub(crate) fn start<T>(
        stream: impl AsyncRead + AsyncWrite + Unpin + Send + 'static,
        local: PeerId,
        remote: PeerId,
        held: Option<Held>,
        register: impl FnOnce(&Self) -> T,
    ) -> (Self, T) {
        let (outbound, frames) = mpsc::channel(1);
        let (open, closing) = watch::channel(());
        let shared = Arc::new(Shared {
            peers: watch::Sender::new(BTreeSet::from([remote.clone()])),
            local,
            remote,
            outbound,
            slots: Arc::new(Semaphore::new(MAX_REQUESTS)),
            closing,
            state: Mutex::default(),
        });
        let network = Self {
            shared,
            _open: Arc::new(open),
        };
        let handlers = register(&network);
        let running = run(stream, network.shared.clone(), frames);
        tokio::spawn(async move {
            running.await;
            drop(held);
        });
        (network, handlers)
    }

    async fn call(
        &self,
        peer: &PeerId,
        kind: Kind,
        protocol: &str,
        payload: Vec<u8>,
    ) -> Result<Frame, NetworkError> {
        if *peer != self.shared.remote {
            return Err(NetworkError::Unreachable(peer.clone()));
        }
        // The peer would refuse it, and end the session.
        if payload.len() > MAX_MESSAGE_BYTES {
            return Err(NetworkError::Timeout(peer.clone()));
        }
        let frame = Frame {
            protocol: protocol.to_owned(),
            payload,
            ..Frame::new(kind, 0)
        };
        match timeout(REQUEST_TIMEOUT, self.shared.clone().exchange(frame)).await {
            Ok(result) => result,
            Err(_) => Err(NetworkError::Timeout(peer.clone())),
        }
    }
}

impl Network for SessionNetwork {
    fn local_peer(&self) -> &PeerId {
        &self.shared.local
    }

    fn peers(&self) -> watch::Receiver<BTreeSet<PeerId>> {
        self.shared.peers.subscribe()
    }

    async fn request(
        &self,
        peer: &PeerId,
        protocol: Protocol,
        payload: Vec<u8>,
    ) -> Result<Vec<u8>, NetworkError> {
        assert!(
            protocol.0.len() <= usize::from(u8::MAX),
            "protocol name too long"
        );
        let answer = self.call(peer, Kind::Request, protocol.0, payload).await?;
        match answer.kind {
            Kind::Response => Ok(answer.payload),
            Kind::NoHandler => Err(NetworkError::NoHandler {
                peer: peer.clone(),
                protocol,
            }),
            _ => Err(NetworkError::Timeout(peer.clone())),
        }
    }

    async fn ping(&self, peer: &PeerId) -> Result<Duration, NetworkError> {
        let started = Instant::now();
        self.call(peer, Kind::Ping, "", Vec::new()).await?;
        Ok(started.elapsed())
    }

    /// The receiver ends with the session.
    fn listen(&self, protocol: Protocol) -> mpsc::Receiver<Incoming> {
        let (sender, receiver) = mpsc::channel(MAX_REQUESTS);
        let mut state = self.shared.state();
        if !state.ended {
            state.listeners.insert(protocol.0, sender);
        }
        receiver
    }
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Send one of this device's requests and wait for its answer. Dropping
    /// the future cancels the request.
    async fn exchange(self: Arc<Self>, mut frame: Frame) -> Result<Frame, NetworkError> {
        let unreachable = || NetworkError::Unreachable(self.remote.clone());
        let slot = self
            .slots
            .clone()
            .acquire_owned()
            .await
            .map_err(|_| unreachable())?;
        let queue = self.outbound.reserve().await.map_err(|_| unreachable())?;

        let (answer, mut answered) = oneshot::channel();
        let id = {
            let mut state = self.state();
            if state.ended {
                return Err(unreachable());
            }
            let id = state.next_id;
            state.next_id += 1;
            state.pending.insert(id, answer);
            id
        };
        frame.id = id;
        queue.send(frame);

        // A task holds the slot, since it outlives a caller that gives up:
        // the peer must learn of the cancellation before the slot is reused.
        let (mut result, response) = oneshot::channel();
        let shared = self.clone();
        tokio::spawn(async move {
            let _slot = slot;
            tokio::select! {
                answer = &mut answered => {
                    if let Ok(answer) = answer {
                        let _ = result.send(answer);
                    }
                }
                () = result.closed() => {
                    shared.state().pending.remove(&id);
                    let _ = shared.outbound.send(Frame::new(Kind::Cancel, id)).await;
                }
            }
        });
        // The request may have left before the connection was lost.
        response
            .await
            .map_err(|_| NetworkError::Timeout(self.remote.clone()))
    }

    /// Handle a frame from the peer. Never waits: were both sides to stop
    /// reading until their writes go through, neither would go on.
    fn receive(self: &Arc<Self>, frame: Frame) -> io::Result<()> {
        let mut state = self.state();
        match frame.kind {
            Kind::Request | Kind::Ping => {
                if state.serving.len() >= MAX_REQUESTS || state.serving.contains_key(&frame.id) {
                    return Err(invalid("unexpected request"));
                }
                let id = frame.id;
                let listener = state.listeners.get(frame.protocol.as_str()).cloned();
                // The lock is held: the task cannot leave `serving` before
                // it is in it.
                let task = tokio::spawn(self.clone().serve(frame, listener));
                state.serving.insert(id, task.abort_handle());
            }
            Kind::Cancel => {
                if let Some(task) = state.serving.remove(&frame.id) {
                    task.abort();
                }
            }
            Kind::Response | Kind::NoHandler | Kind::NoResponse => {
                // Absent when the request was cancelled in the meantime.
                if let Some(answer) = state.pending.remove(&frame.id) {
                    let _ = answer.send(frame);
                }
            }
        }
        Ok(())
    }

    /// Answer one of the peer's requests.
    async fn serve(self: Arc<Self>, frame: Frame, listener: Option<mpsc::Sender<Incoming>>) {
        let id = frame.id;
        let mut closing = self.closing.clone();
        let answer = tokio::select! {
            // An answer given just before closing is still sent.
            biased;
            answer = answer(frame, listener, self.remote.clone()) => answer,
            _ = closing.changed() => return,
        };
        let Ok(queue) = self.outbound.reserve().await else {
            return;
        };
        // From here a cancellation cannot stop the answer, and the peer can
        // reuse the slot as soon as it reads it.
        self.state().serving.remove(&id);
        queue.send(answer);
    }

    /// Refuse new requests and tell everyone the peer is gone.
    fn end(&self) {
        let mut state = self.state();
        state.ended = true;
        state.listeners.clear();
        state.pending.clear();
        drop(state);
        self.peers.send_replace(BTreeSet::new());
    }
}

async fn answer(frame: Frame, listener: Option<mpsc::Sender<Incoming>>, from: PeerId) -> Frame {
    let id = frame.id;
    if frame.kind == Kind::Ping {
        return Frame::new(Kind::Response, id);
    }
    let Some(listener) = listener else {
        return Frame::new(Kind::NoHandler, id);
    };
    let (reply, response) = oneshot::channel();
    let incoming = Incoming::new(from, frame.payload, reply);
    if listener.send(incoming).await.is_err() {
        return Frame::new(Kind::NoHandler, id);
    }
    drop(listener);
    match response.await {
        Ok(payload) if payload.len() <= MAX_MESSAGE_BYTES => Frame {
            payload,
            ..Frame::new(Kind::Response, id)
        },
        _ => Frame::new(Kind::NoResponse, id),
    }
}

/// Owns the stream, until the session closes or the connection is lost.
async fn run(
    stream: impl AsyncRead + AsyncWrite + Unpin + Send + 'static,
    shared: Arc<Shared>,
    frames: mpsc::Receiver<Frame>,
) {
    let (mut reader, writer) = tokio::io::split(stream);
    let mut writing = Box::pin(write_frames(writer, frames));
    let mut closing = shared.closing.clone();
    let closed = {
        let mut reading = Box::pin(read_frames(&mut reader, &shared));
        tokio::select! {
            _ = &mut reading => false,
            written = &mut writing => {
                if let Err(error) = &written {
                    log::warn!("the connection to the other device failed: {error}");
                }
                // The peer may have answered before it closed the connection.
                // One that stopped reading has had its time already.
                if !matches!(written, Err(error) if error.kind() == io::ErrorKind::TimedOut) {
                    tokio::select! {
                        _ = timeout(CLOSE_TIMEOUT, reading) => {}
                        _ = closing.changed() => {}
                    }
                }
                false
            }
            _ = closing.changed() => true,
        }
    };
    if closed {
        shared.end();
        // Writing ends once the last task with an answer to send is done.
        drop(shared);
        // Reading ends when the peer, having read everything, closes too.
        let mut discarded = tokio::io::sink();
        let draining = tokio::io::copy(&mut reader, &mut discarded);
        let _ = timeout(CLOSE_TIMEOUT, async { tokio::join!(writing, draining) }).await;
    } else {
        // Closes the queue first: a request is either refused by it, or
        // already pending and dropped by `end`.
        drop(writing);
        shared.end();
        for (_, task) in shared.state().serving.drain() {
            task.abort();
        }
    }
}

async fn read_frames(mut reader: impl AsyncRead + Unpin, shared: &Arc<Shared>) -> io::Result<()> {
    loop {
        shared.receive(read_frame(&mut reader).await?)?;
    }
}

async fn read_frame(reader: &mut (impl AsyncRead + Unpin)) -> io::Result<Frame> {
    let kind = match reader.read_u8().await? {
        0 => Kind::Request,
        1 => Kind::Ping,
        2 => Kind::Cancel,
        3 => Kind::Response,
        4 => Kind::NoHandler,
        5 => Kind::NoResponse,
        _ => return Err(invalid("unknown frame kind")),
    };
    let id = reader.read_u64().await?;
    let protocol_len = usize::from(reader.read_u8().await?);
    let payload_len = reader.read_u32().await? as usize;
    if payload_len > MAX_MESSAGE_BYTES {
        return Err(invalid("payload too large"));
    }
    let protocol = String::from_utf8(read_bytes(reader, protocol_len).await?)
        .map_err(|_| invalid("protocol name is not UTF-8"))?;
    let payload = read_bytes(reader, payload_len).await?;
    Ok(Frame {
        kind,
        id,
        protocol,
        payload,
    })
}

/// Memory grows with what arrives, not with the announced length.
async fn read_bytes(reader: &mut (impl AsyncRead + Unpin), len: usize) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    reader.take(len as u64).read_to_end(&mut bytes).await?;
    if bytes.len() < len {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    Ok(bytes)
}

async fn write_frames(
    mut writer: impl AsyncWrite + Unpin,
    mut frames: mpsc::Receiver<Frame>,
) -> io::Result<()> {
    while let Some(frame) = frames.recv().await {
        let mut head = Vec::with_capacity(HEADER_BYTES + frame.protocol.len());
        head.push(frame.kind as u8);
        head.extend(frame.id.to_be_bytes());
        head.push(frame.protocol.len() as u8);
        head.extend((frame.payload.len() as u32).to_be_bytes());
        head.extend(frame.protocol.as_bytes());
        write_all(&mut writer, &head).await?;
        write_all(&mut writer, &frame.payload).await?;
        timeout(STALL_TIMEOUT, writer.flush()).await??;
    }
    timeout(CLOSE_TIMEOUT, writer.shutdown()).await?
}

/// Large payloads may take long on a slow link, as long as they progress.
async fn write_all(writer: &mut (impl AsyncWrite + Unpin), mut bytes: &[u8]) -> io::Result<()> {
    while !bytes.is_empty() {
        match timeout(STALL_TIMEOUT, writer.write(bytes)).await?? {
            0 => return Err(io::ErrorKind::WriteZero.into()),
            written => bytes = &bytes[written..],
        }
    }
    Ok(())
}

fn invalid(reason: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, reason)
}

#[cfg(test)]
mod tests;
