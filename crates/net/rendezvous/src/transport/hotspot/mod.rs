//! The temporary access point of an Android device. Both devices derive its
//! name and password from the code, so nobody picks a network or types a
//! password. The device that opened it listens for the connection.
//!
//! Android opens it (`DirectWifi.java`). Android, iOS (`AndroidHotspot.swift`)
//! and Linux ([`linux`]) join it. When the receiver opens it, the sender has
//! to learn that it is there: Linux sees it, iOS waits for a Bluetooth signal
//! (`HotspotSignal.kt`, `HotspotSignal.swift`).
use std::net::Ipv4Addr;
use std::sync::Arc;
use std::time::Duration;

use tape_network::pairing::Channel;
use tokio::time::Instant;

use crate::native::OpenLink;
use crate::{Code, Error, Held, Link, NativeLinks, Notice, channel};

#[cfg(target_os = "linux")]
mod linux;

/// From joining the network to the end of the handshake.
const PATIENCE: Duration = Duration::from_secs(20);
/// Before asking again for Bluetooth, which the user may turn on meanwhile.
const BLUETOOTH_RETRY: Duration = Duration::from_secs(2);
/// Bluetooth works if listening has not failed by then.
const BLUETOOTH_FAILS: Duration = Duration::from_secs(1);
/// For the other device to open its access point.
#[cfg(target_os = "linux")]
const APPEARS: Duration = Duration::from_secs(60);

/// Open the access point, for the listener already bound on every address.
pub(crate) async fn open(
    native: Option<&Arc<dyn NativeLinks>>,
    code: &Code,
    signal: Option<String>,
) -> Result<(OpenLink, Ipv4Addr), Error> {
    let link = Link::HostHotspot {
        ssid: code.ssid(),
        passphrase: code.passphrase(),
        signal,
    };
    OpenLink::open(native, link).await
}

/// Open the access point and wait on it for the other device.
pub(crate) async fn accept(
    native: Option<&Arc<dyn NativeLinks>>,
    code: &Code,
    port: u16,
    expires: Instant,
) -> Result<(Channel, Held), Error> {
    let signal = code.sender().needs_signal().then(|| code.signal());
    let (link, address) = open(native, code, signal).await?;
    let listener = channel::listen(address, port).await?;
    let (channel, _) = channel::accept(listener, code, expires).await?;
    Ok((channel, Box::new(link)))
}

/// Join the access point the sender opened.
pub(crate) async fn connect(
    native: Option<&Arc<dyn NativeLinks>>,
    code: &Code,
    port: u16,
) -> Result<(Channel, Held), Error> {
    #[cfg(target_os = "linux")]
    if native.is_none() {
        let device = tokio::time::timeout(APPEARS, linux::appears(code.ssid()))
            .await
            .map_err(|_| Error::NotFound)??;
        return join_linux(device, code, port).await;
    }
    join_native(native, code, port).await
}

/// Join the access point the receiver opens, once it is there.
pub(crate) async fn connect_when_open(
    native: Option<&Arc<dyn NativeLinks>>,
    code: &Code,
    port: u16,
    notice: impl Fn(Notice),
) -> Result<(Channel, Held), Error> {
    #[cfg(target_os = "linux")]
    if native.is_none() {
        let Ok(device) = linux::appears(code.ssid()).await else {
            // No Wi-Fi here: the other transports remain.
            return std::future::pending().await;
        };
        notice(Notice::Joining);
        return join_linux(device, code, port).await;
    }
    hear(native, code, &notice).await;
    notice(Notice::Joining);
    join_native(native, code, port).await
}

/// Wait for the receiver's signal. Without Bluetooth the other transports
/// remain, so say so and keep trying.
async fn hear(native: Option<&Arc<dyn NativeLinks>>, code: &Code, notice: &impl Fn(Notice)) {
    let mut told = false;
    loop {
        let mut heard = std::pin::pin!(OpenLink::await_signal(native, code.signal()));
        let result = match tokio::time::timeout(BLUETOOTH_FAILS, &mut heard).await {
            Ok(result) => result,
            Err(_) => {
                if std::mem::take(&mut told) {
                    notice(Notice::Limited(None));
                }
                heard.await
            }
        };
        match result {
            Ok(()) => return,
            Err(Error::Link(reason)) if !told => {
                told = true;
                notice(Notice::Limited(Some(reason)));
            }
            Err(_) => {}
        }
        tokio::time::sleep(BLUETOOTH_RETRY).await;
    }
}

async fn join_native(
    native: Option<&Arc<dyn NativeLinks>>,
    code: &Code,
    port: u16,
) -> Result<(Channel, Held), Error> {
    let link = Link::JoinHotspot {
        ssid: code.ssid(),
        passphrase: code.passphrase(),
    };
    let (link, address) = OpenLink::open(native, link).await?;
    let channel = channel::dial((address, port).into(), code, PATIENCE).await?;
    Ok((channel, Box::new(link)))
}

#[cfg(target_os = "linux")]
async fn join_linux(device: String, code: &Code, port: u16) -> Result<(Channel, Held), Error> {
    let (connection, gateway) = linux::join(device, code.ssid(), code.passphrase()).await?;
    let channel = channel::dial((gateway, port).into(), code, PATIENCE).await?;
    Ok((channel, Box::new(connection)))
}
