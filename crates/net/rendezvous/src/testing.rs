//! Sessions over loopback, without looking for a device.
use std::net::Ipv4Addr;

use tape_network::pairing::INVITATION_LIFETIME;
use tokio::time::Instant;

use crate::{Code, Operation, Platform, Session, channel};

/// The two ends of one session: the sender's, then the receiver's.
pub async fn sessions(operation: Operation) -> (Session, Session) {
    let code = Code::generate(Platform::current(), operation);
    let listener = channel::listen(Ipv4Addr::LOCALHOST, 0).await.unwrap();
    let address = listener.local_addr().unwrap();
    let expires = Instant::now() + INVITATION_LIFETIME;
    let (host, guest) = tokio::join!(
        channel::accept(listener, &code, expires),
        channel::dial(address, &code, INVITATION_LIFETIME)
    );
    let start = |channel| Session::start(operation, channel, None, |_| ()).0;
    (start(host.unwrap().0), start(guest.unwrap()))
}
