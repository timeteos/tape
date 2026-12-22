//! What only Kotlin or Swift can do with the radio. The mobile apps implement
//! [`NativeLinks`] (`android/`, `ios/`). Desktop has none.
use std::fmt;
use std::net::Ipv4Addr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use tokio::sync::oneshot;

use crate::Error;

/// Something the platform does until it is closed. The names come from the
/// invitation.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Enum))]
pub enum Link {
    /// Open an access point, then say so over Bluetooth to the device that
    /// awaits `signal`, a UUID. Its address is this device's on it.
    HostHotspot {
        ssid: String,
        passphrase: String,
        signal: Option<String>,
    },
    /// Join another device's access point. Its address is that device's.
    JoinHotspot { ssid: String, passphrase: String },
    /// Relay TCP between [`PORT`](crate::PORT) on loopback and a device found
    /// under `service`. The host announces it. Its address is loopback.
    ApplePeer { service: String, hosting: bool },
    /// Wait for `signal` over Bluetooth. Opens once it is given, without an
    /// address.
    AwaitSignal { signal: String },
}

/// Both return at once. `id` tells one attempt from another, even for the
/// same `link`.
#[cfg_attr(feature = "uniffi", uniffi::export(with_foreign))]
pub trait NativeLinks: Send + Sync {
    /// Start opening `link`, then answer `reply`. Not `open`: a keyword in
    /// Swift, which UniFFI escapes in the C header too.
    fn open_link(&self, id: u64, link: Link, reply: Arc<LinkReply>) -> Result<(), LinkError>;
    /// Close it, open or not yet. Does nothing for one already closed.
    fn close_link(&self, id: u64) -> Result<(), LinkError>;
}

/// Kotlin or Swift threw.
#[derive(Debug)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Error))]
pub enum LinkError {
    Failure { reason: String },
}

impl fmt::Display for LinkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self::Failure { reason } = self;
        f.write_str(reason)
    }
}

impl std::error::Error for LinkError {}

#[cfg(feature = "uniffi")]
impl From<uniffi::UnexpectedUniFFICallbackError> for LinkError {
    fn from(error: uniffi::UnexpectedUniFFICallbackError) -> Self {
        Self::Failure {
            reason: error.to_string(),
        }
    }
}

type Answer = Result<Option<String>, String>;

/// Takes one answer. Later ones are ignored.
#[cfg_attr(feature = "uniffi", derive(uniffi::Object))]
pub struct LinkReply(Mutex<Option<oneshot::Sender<Answer>>>);

#[cfg_attr(feature = "uniffi", uniffi::export)]
impl LinkReply {
    /// `address`: the IPv4 address of the link, if it has one (see [`Link`]).
    pub fn opened(&self, address: Option<String>) {
        self.send(Ok(address));
    }

    /// `reason` is shown to the user.
    pub fn failed(&self, reason: String) {
        self.send(Err(reason));
    }
}

impl LinkReply {
    fn send(&self, answer: Answer) {
        if let Some(reply) = self.0.lock().unwrap().take() {
            let _ = reply.send(answer);
        }
    }
}

/// Closes its link when dropped, even while it opens.
pub(crate) struct OpenLink {
    links: Arc<dyn NativeLinks>,
    id: u64,
}

impl OpenLink {
    pub(crate) async fn open(
        links: Option<&Arc<dyn NativeLinks>>,
        link: Link,
    ) -> Result<(Self, Ipv4Addr), Error> {
        let (open, address) = Self::start(links, link).await?;
        let address = address.and_then(|address| address.parse().ok());
        let address =
            address.ok_or_else(|| Error::Link("The direct connection has no address.".into()))?;
        Ok((open, address))
    }

    /// Wait until the other device gives `signal`.
    pub(crate) async fn await_signal(
        links: Option<&Arc<dyn NativeLinks>>,
        signal: String,
    ) -> Result<(), Error> {
        Self::start(links, Link::AwaitSignal { signal }).await?;
        Ok(())
    }

    async fn start(
        links: Option<&Arc<dyn NativeLinks>>,
        link: Link,
    ) -> Result<(Self, Option<String>), Error> {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let links = links.cloned().ok_or(Error::Unsupported)?;
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let (reply, answer) = oneshot::channel();
        let reply = Arc::new(LinkReply(Mutex::new(Some(reply))));
        let open = Self { links, id };
        let opening = open.links.open_link(id, link, reply);
        opening.map_err(|error| Error::Link(error.to_string()))?;
        let address = answer
            .await
            .map_err(|_| Error::Unsupported)?
            .map_err(Error::Link)?;
        Ok((open, address))
    }
}

impl Drop for OpenLink {
    fn drop(&mut self) {
        if let Err(error) = self.links.close_link(self.id) {
            log::warn!("closing a direct connection failed: {error}");
        }
    }
}
