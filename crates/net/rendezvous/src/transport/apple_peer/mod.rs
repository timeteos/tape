//! Two Apple devices, over peer-to-peer Wi-Fi or the network they share.
//! Swift finds the other device and relays its connection to loopback
//! (`ApplePeer.swift`).
use std::net::Ipv4Addr;
use std::sync::Arc;
use std::time::Duration;

use tape_network::pairing::Channel;

use crate::native::OpenLink;
use crate::{Code, Error, Link, NativeLinks, channel};

/// The relay takes the connection before it has found the host: this covers
/// the search and the handshake.
const PATIENCE: Duration = Duration::from_secs(45);

/// Announce the listener already bound on loopback.
pub(crate) async fn announce(
    native: Option<&Arc<dyn NativeLinks>>,
    code: &Code,
) -> Result<(OpenLink, Ipv4Addr), Error> {
    open(native, code, true).await
}

pub(crate) async fn connect(
    native: Option<&Arc<dyn NativeLinks>>,
    code: &Code,
    port: u16,
) -> Result<(Channel, OpenLink), Error> {
    let (link, address) = open(native, code, false).await?;
    let channel = channel::dial((address, port).into(), code, PATIENCE).await?;
    Ok((channel, link))
}

async fn open(
    native: Option<&Arc<dyn NativeLinks>>,
    code: &Code,
    hosting: bool,
) -> Result<(OpenLink, Ipv4Addr), Error> {
    let service = code.service();
    OpenLink::open(native, Link::ApplePeer { service, hosting }).await
}
