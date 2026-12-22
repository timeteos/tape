//! One authenticated connection over TCP, whatever network carries it. Both
//! devices prove they know the code (ADR 0004).
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU8, Ordering},
};
use std::time::Duration;

use tape_network::pairing::{self, Channel, MAX_ATTEMPTS};
use tokio::net::{TcpListener, TcpStream};
use tokio::time::{Instant, sleep, timeout, timeout_at};

use crate::{Code, Error};

const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(20);

/// Listen on `address`. A share that just ended may still hold the port.
pub(crate) async fn listen(address: Ipv4Addr, port: u16) -> Result<TcpListener, Error> {
    let mut tries = 0;
    loop {
        match TcpListener::bind((address, port)).await {
            Ok(listener) => return Ok(listener),
            Err(_) if tries < 20 => tries += 1,
            Err(error) => return Err(error.into()),
        }
        sleep(Duration::from_millis(100)).await;
    }
}

/// The first device to prove it knows the code, until `expires` or too many
/// wrong guesses. With this device's address on the connection.
pub(crate) async fn accept(
    listener: TcpListener,
    code: &Code,
    expires: Instant,
) -> Result<(Channel, Ipv4Addr), Error> {
    let password: Arc<str> = code.text().into();
    let budget = Arc::new(Budget {
        remaining: AtomicU8::new(MAX_ATTEMPTS),
        claimed: AtomicBool::new(false),
        expires,
    });
    let wait = async {
        let mut active = tokio::task::JoinSet::new();
        loop {
            let may_try = budget.remaining.load(Ordering::Relaxed) > 0;
            tokio::select! {
                Some(result) = active.join_next(), if !active.is_empty() => {
                    if let Ok(Some(accepted)) = result {
                        return Ok(accepted);
                    }
                }
                accepted = listener.accept(), if may_try && active.len() < 4 => {
                    let (tcp, _) = match accepted {
                        Ok(accepted) => accepted,
                        Err(e) if e.kind() == std::io::ErrorKind::ConnectionAborted => continue,
                        Err(e) => return Err(Error::from(e)),
                    };
                    let budget = budget.clone();
                    let password = password.clone();
                    active.spawn(async move {
                        let IpAddr::V4(address) = tcp.local_addr().ok()?.ip() else {
                            return None;
                        };
                        let exchange = pairing::accept_channel(tcp, &password,
                            || budget.reserve(), || budget.claim());
                        let channel = timeout(HANDSHAKE_TIMEOUT, exchange).await.ok()?.ok()?;
                        Some((channel, address))
                    });
                }
                else => return Err(Error::Refused),
            }
        }
    };
    timeout_at(expires, wait)
        .await
        .map_err(|_| Error::Refused)?
}

/// Connect to `address` within `patience`. The route or the listener may not
/// be ready at once.
pub(crate) async fn dial(
    address: SocketAddr,
    code: &Code,
    patience: Duration,
) -> Result<Channel, Error> {
    timeout(patience, async {
        loop {
            if let Ok(tcp) = TcpStream::connect(address).await {
                return authenticate(tcp, code).await;
            }
            sleep(Duration::from_millis(250)).await;
        }
    })
    .await
    .map_err(|_| Error::NotFound)?
}

pub(crate) async fn authenticate(tcp: TcpStream, code: &Code) -> Result<Channel, Error> {
    Ok(pairing::connect_channel(tcp, &code.text()).await?)
}

struct Budget {
    remaining: AtomicU8,
    claimed: AtomicBool,
    expires: Instant,
}

impl Budget {
    fn reserve(&self) -> bool {
        Instant::now() < self.expires
            && self
                .remaining
                .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1))
                .is_ok()
    }

    fn claim(&self) -> bool {
        Instant::now() < self.expires && !self.claimed.swap(true, Ordering::Relaxed)
    }
}
