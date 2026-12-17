//! Session-scoped RPC for Tape players. Payloads contain playback data only.
//! The application supplies the command vocabulary and checks library membership.
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::time::Duration;
use tape_network::{Network, PeerId, Protocol};

pub const PROTOCOL: Protocol = Protocol("tape.remote/1");

#[derive(Serialize, Deserialize, Debug)]
pub enum Request<C> {
    Summary,
    Watch {
        since: Option<(u64, u64)>,
    },
    Page {
        session: u64,
        start: Option<usize>,
        version: u64,
    },
    Command {
        session: u64,
        controller: u64,
        sequence: u64,
        action: C,
    },
}

pub async fn call<C: Serialize, R: DeserializeOwned>(
    net: &impl Network,
    peer: &PeerId,
    library: &str,
    request: Request<C>,
) -> Result<R, String> {
    let bytes = serde_json::to_vec(&(library, request)).map_err(|e| e.to_string())?;
    let response = tokio::time::timeout(Duration::from_secs(8), net.request(peer, PROTOCOL, bytes))
        .await
        .map_err(|_| "Player timed out".to_string())?
        .map_err(|e| e.to_string())?;
    serde_json::from_slice::<Result<R, String>>(&response).map_err(|e| e.to_string())?
}

/// Bound concurrent long polls and cancel them when the library closes.
pub async fn serve<C, R, F, Fut>(
    mut inbox: tokio::sync::mpsc::Receiver<tape_network::Incoming>,
    library: String,
    handler: F,
) where
    C: DeserializeOwned + Send + 'static,
    R: Serialize + Send + 'static,
    F: Fn(PeerId, Request<C>) -> Fut,
    Fut: Future<Output = Result<R, String>> + Send + 'static,
{
    let mut tasks = tokio::task::JoinSet::new();
    loop {
        tokio::select! {
            _ = tasks.join_next(), if !tasks.is_empty() => {},
            msg = inbox.recv(), if tasks.len() < 32 => {
                let Some(msg) = msg else { break };
                if msg.payload().len() > 1024 * 1024 { continue }
                let Ok((id, request)) = serde_json::from_slice::<(String, Request<C>)>(msg.payload()) else { continue };
                if id != library { continue }
                let future = handler(msg.from().clone(), request);
                tasks.spawn(async move {
                    if let Ok(bytes) = serde_json::to_vec(&future.await) { msg.respond(bytes) }
                });
            }
        }
    }
}
