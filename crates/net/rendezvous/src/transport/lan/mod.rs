//! The network both devices are already on. The sender announces the code's
//! service name over mDNS, and the receiver looks for it.
//!
//! iOS gives apps no multicast sockets: there [`apple_peer`] does both, its
//! service being the same.
//!
//! [`apple_peer`]: super::apple_peer
#[cfg(not(target_os = "ios"))]
mod mdns;
#[cfg(not(target_os = "ios"))]
pub(crate) use mdns::{announce, connect};

#[cfg(target_os = "ios")]
pub(crate) use ios::{announce, connect};

#[cfg(target_os = "ios")]
mod ios {
    use std::sync::Arc;

    use tape_network::pairing::Channel;

    use crate::native::OpenLink;
    use crate::{Code, Error, NativeLinks, transport::apple_peer};

    /// [`apple_peer::announce`] already covers this network.
    pub(crate) fn announce(_: &Code, _: u16) -> Result<(), Error> {
        Ok(())
    }

    pub(crate) async fn connect(
        native: Option<&Arc<dyn NativeLinks>>,
        code: &Code,
        port: u16,
    ) -> Result<(Channel, OpenLink), Error> {
        apple_peer::connect(native, code, port).await
    }
}
