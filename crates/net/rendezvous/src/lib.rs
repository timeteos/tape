//! An invitation between two devices yields an isolated network (ADR 0019).
//! Only the application assigns meaning to the operation and installs handlers.
//!
//! [`route`] picks the network from the two platforms, [`transport`] has one
//! module for each, and [`channel`] authenticates the connection it makes.
mod channel;
mod code;
mod error;
#[cfg(feature = "uniffi")]
pub mod mobile;
mod native;
mod route;
mod session;
#[cfg(any(test, feature = "testing"))]
pub mod testing;
mod transport;

#[cfg(feature = "uniffi")]
uniffi::setup_scaffolding!();

use std::any::Any;
use std::net::Ipv4Addr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use tape_network::PeerId;
use tape_network::pairing::{Channel, INVITATION_LIFETIME};
use tokio::time::{Instant, timeout, timeout_at};

pub use code::Code;
pub use error::Error;
use native::OpenLink;
pub use native::{Link, LinkError, LinkReply, NativeLinks};
pub use route::{Host, Platform, Transport, routes};
pub use session::SessionNetwork;
use transport::{apple_peer, hotspot, lan};

/// The TCP port on an access point and on Apple's loopback relay, where the
/// other side cannot be told another one.
pub const PORT: u16 = 42871;

/// How long to look for the sender on the network, before leaving it.
const LAN_PATIENCE: Duration = Duration::from_secs(5);
/// The same when no other transport follows.
const LAN_ONLY_PATIENCE: Duration = Duration::from_secs(20);

type Held = Box<dyn Any + Send + Sync>;

/// The application assigns the two values to its operations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Operation(pub bool);

pub struct Session {
    pub operation: Operation,
    pub peer: PeerId,
    pub network: SessionNetwork,
}

impl Session {
    fn start<T>(
        operation: Operation,
        channel: Channel,
        held: Option<Held>,
        register: impl FnOnce(&SessionNetwork) -> T,
    ) -> (Self, T) {
        let peer = channel.remote.clone();
        let (network, handlers) = SessionNetwork::start(
            channel.stream,
            channel.local,
            channel.remote,
            held,
            register,
        );
        let session = Self {
            operation,
            peer,
            network,
        };
        (session, handlers)
    }
}

/// What the sender hears while it waits for the receiver.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Notice {
    /// This device leaves its Wi-Fi for the other's access point.
    Joining,
    /// Some devices cannot reach this one, and what the user can do about it.
    /// `None` once they can.
    Limited(Option<String>),
}

/// How this device meets others.
#[derive(Clone)]
pub struct Rendezvous {
    platform: Platform,
    native: Option<Arc<dyn NativeLinks>>,
    port: u16,
}

impl Rendezvous {
    pub fn new(native: Option<Arc<dyn NativeLinks>>) -> Self {
        Self {
            platform: Platform::current(),
            native,
            port: PORT,
        }
    }

    /// A one-time invitation. Nothing is announced before it is accepted.
    pub fn invite(&self, operation: Operation) -> Invitation {
        Invitation {
            code: Code::generate(self.platform, operation),
            rendezvous: self.clone(),
            expires: Instant::now() + INVITATION_LIFETIME,
        }
    }

    /// Reach the device that made `code`. `trying` hears each transport as
    /// its turn comes.
    pub async fn connect(&self, code: &Code, trying: impl Fn(Transport)) -> Result<Session, Error> {
        let routes = routes(code.sender(), self.platform);
        let mut failure = Error::NotFound;
        for transport in routes {
            trying(*transport);
            match self.connect_over(*transport, code, routes.len() == 1).await {
                Ok((channel, held)) => {
                    return Ok(Session::start(code.operation(), channel, Some(held), |_| ()).0);
                }
                // The device was reached: another way leads to the same answer.
                Err(Error::Refused) => return Err(Error::Refused),
                // An unreachable network says less than why the next one failed.
                Err(error) => failure = error,
            }
        }
        Err(failure)
    }

    async fn connect_over(
        &self,
        transport: Transport,
        code: &Code,
        only: bool,
    ) -> Result<(Channel, Held), Error> {
        let native = self.native.as_ref();
        match transport {
            Transport::Lan => {
                let patience = if only {
                    LAN_ONLY_PATIENCE
                } else {
                    LAN_PATIENCE
                };
                let (channel, held) = timeout(patience, lan::connect(native, code, self.port))
                    .await
                    .map_err(|_| Error::NotFound)??;
                Ok((channel, Box::new(held)))
            }
            Transport::ApplePeer => {
                let (channel, held) = apple_peer::connect(native, code, self.port).await?;
                Ok((channel, Box::new(held)))
            }
            Transport::Hotspot(Host::Sender) => hotspot::connect(native, code, self.port).await,
            Transport::Hotspot(Host::Receiver) => {
                let expires = Instant::now() + INVITATION_LIFETIME;
                hotspot::accept(native, code, self.port, expires).await
            }
        }
    }
}

/// Dropping this value (or cancelling accept) withdraws the invitation.
pub struct Invitation {
    code: Code,
    rendezvous: Rendezvous,
    expires: Instant,
}

impl Invitation {
    pub fn code(&self) -> &Code {
        &self.code
    }

    /// Wait for the other device on every transport it may use, and install
    /// listeners before its first request can be dispatched: for example
    /// `accept_with(notice, |net| net.listen(ECHO))`.
    pub async fn accept_with<T>(
        self,
        notice: impl Fn(Notice),
        register: impl FnOnce(&SessionNetwork) -> T,
    ) -> Result<(Session, T), Error> {
        let (channel, held) = timeout_at(self.expires, self.reach(notice))
            .await
            .map_err(|_| Error::Refused)??;
        Ok(Session::start(
            self.code.operation(),
            channel,
            held,
            register,
        ))
    }

    /// The authenticated connection, and what keeps it up. The transports it
    /// did not need are closed.
    async fn reach(&self, notice: impl Fn(Notice)) -> Result<(Channel, Option<Held>), Error> {
        let Rendezvous {
            platform,
            native,
            port,
        } = &self.rendezvous;
        let offered = route::offered(*platform);
        // One listener serves every transport on which the other device comes
        // here: they share one budget of guesses. Apple's only hears the relay.
        let (address, own_port) = match platform {
            Platform::Apple => (Ipv4Addr::LOCALHOST, *port),
            Platform::Android => (Ipv4Addr::UNSPECIFIED, *port),
            Platform::Linux | Platform::Desktop => (Ipv4Addr::UNSPECIFIED, 0),
        };
        let listener = channel::listen(address, own_port).await?;
        let own_port = listener.local_addr()?.port();

        // Once this device joins the other, what is missing no longer matters.
        let joining = AtomicBool::new(false);
        let notice = |news: Notice| match news {
            Notice::Joining => {
                joining.store(true, Ordering::Relaxed);
                notice(news);
            }
            Notice::Limited(_) if joining.load(Ordering::Relaxed) => {}
            Notice::Limited(_) => notice(news),
        };
        let joins = offered.contains(&Transport::Hotspot(Host::Receiver));
        let mut links = Vec::new();
        let (channel, reached) = tokio::select! {
            accepted = channel::accept(listener, &self.code, self.expires) => accepted?,
            joined = hotspot::connect_when_open(native.as_ref(), &self.code, *port, &notice), if joins => {
                let (channel, held) = joined?;
                return Ok((channel, Some(held)));
            }
            failure = self.announce(&offered, own_port, &mut links, &notice) => return Err(failure),
        };
        let link = links.into_iter().find(|(_, address)| *address == reached);
        Ok((channel, link.map(|(link, _)| Box::new(link) as Held)))
    }

    /// Let the other device come here on every transport `offered`, each of
    /// `links` with this device's address on it. Ends only when no transport
    /// is left, with the reason: a missing permission only takes one away.
    async fn announce(
        &self,
        offered: &[Transport],
        port: u16,
        links: &mut Vec<(OpenLink, Ipv4Addr)>,
        notice: &impl Fn(Notice),
    ) -> Error {
        let native = self.rendezvous.native.as_ref();
        // Withdrawn when this ends.
        let mut _lan = None;
        let mut failure = None;
        let mut left = false;
        for transport in offered {
            let announced = match transport {
                Transport::Lan => lan::announce(&self.code, port).map(|open| _lan = Some(open)),
                Transport::ApplePeer => apple_peer::announce(native, &self.code)
                    .await
                    .map(|link| links.push(link)),
                Transport::Hotspot(Host::Sender) => hotspot::open(native, &self.code, None)
                    .await
                    .map(|link| links.push(link)),
                // This device goes to the other one.
                Transport::Hotspot(Host::Receiver) => Ok(()),
            };
            match announced {
                Ok(()) => left = true,
                Err(error) => failure = Some((*transport, error)),
            }
        }
        match failure {
            Some((_, error)) if !left => return error,
            // Being on no network is no fault when another way remains.
            Some((transport, error)) if transport != Transport::Lan => {
                notice(Notice::Limited(Some(error.to_string())));
            }
            _ => {}
        }
        std::future::pending().await
    }
}

#[cfg(test)]
mod tests;
