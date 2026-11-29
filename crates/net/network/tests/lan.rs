//! The real network over localhost: trust, requests, pairing.

#![cfg(feature = "lan")]

use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use tape_core::ops::DeviceId;
use tape_network::identity::{Identity, peer_id_of};
use tape_network::lan::{LanConfig, LanNetwork, MemoryPeers, Peers};
use tape_network::pairing::{InvitedLibrary, MAX_ATTEMPTS, PairingError};
use tape_network::pairing_code::PairingCode;
use tape_network::{Network, NetworkError, Protocol};

const ECHO: Protocol = Protocol("test.echo/1");

struct Device {
    network: LanNetwork,
    peers: Arc<MemoryPeers>,
}

impl Device {
    async fn start() -> Self {
        let peers = Arc::new(MemoryPeers::new());
        peers.set_secret(Some(tape_core::ops::DiscoverySecret([7; 32])));
        let config = LanConfig {
            connect_timeout: Duration::from_secs(2),
            request_timeout: Duration::from_secs(5),
        };
        let network = LanNetwork::start(Identity::generate().unwrap(), peers.clone(), config)
            .await
            .unwrap();
        Self { network, peers }
    }

    fn address(&self) -> SocketAddr {
        SocketAddr::from((Ipv4Addr::LOCALHOST, self.network.local_addr().port()))
    }

    fn trust(&self, other: &Device) {
        self.peers
            .trust(other.network.identity().key(), Some(other.address()));
    }

    fn echo(&self) {
        let mut incoming = self.network.listen(ECHO);
        tokio::spawn(async move {
            while let Some(request) = incoming.recv().await {
                let mut reply = request.from().0.clone().into_bytes();
                reply.extend_from_slice(b": ");
                reply.extend_from_slice(request.payload());
                request.respond(reply);
            }
        });
    }
}

#[tokio::test]
async fn trusted_devices_exchange_requests_both_ways() {
    let laptop = Device::start().await;
    let phone = Device::start().await;
    laptop.trust(&phone);
    phone.trust(&laptop);
    laptop.echo();
    phone.echo();

    let reply = phone
        .network
        .request(laptop.network.local_peer(), ECHO, b"hello".to_vec())
        .await
        .unwrap();
    // The laptop knows who asked: the phone's id, proven inside TLS.
    assert_eq!(
        reply,
        format!("{}: hello", phone.network.local_peer()).into_bytes()
    );
    let reply = laptop
        .network
        .request(phone.network.local_peer(), ECHO, vec![0; 100_000])
        .await
        .unwrap();
    assert_eq!(reply.len(), 18 + 100_000);

    phone
        .network
        .ping(laptop.network.local_peer())
        .await
        .unwrap();
    assert!(
        phone
            .network
            .peers()
            .borrow()
            .contains(laptop.network.local_peer())
    );
    assert_eq!(
        phone
            .network
            .request(
                laptop.network.local_peer(),
                Protocol("nobody.serves/1"),
                vec![]
            )
            .await,
        Err(NetworkError::NoHandler {
            peer: laptop.network.local_peer().clone(),
            protocol: Protocol("nobody.serves/1"),
        })
    );
}

#[tokio::test]
async fn a_device_that_is_not_trusted_is_refused() {
    let laptop = Device::start().await;
    let stranger = Device::start().await;
    laptop.echo();
    // The stranger knows the laptop, the laptop does not know it.
    stranger.trust(&laptop);
    stranger
        .peers
        .set_secret(Some(tape_core::ops::DiscoverySecret([9; 32])));
    let result = stranger
        .network
        .request(laptop.network.local_peer(), ECHO, b"hi".to_vec())
        .await;
    assert!(
        matches!(
            result,
            Err(NetworkError::Unreachable(_) | NetworkError::Timeout(_))
        ),
        "{result:?}"
    );
    // A peer nobody trusts cannot even be called.
    let unknown = peer_id_of(&Identity::generate().unwrap().key());
    assert_eq!(
        laptop.network.request(&unknown, ECHO, vec![]).await,
        Err(NetworkError::Unreachable(unknown))
    );
}

#[tokio::test]
async fn another_device_at_the_expected_address_is_not_taken_for_the_peer() {
    let laptop = Device::start().await;
    let impostor = Device::start().await;
    let phone = Device::start().await;
    impostor.echo();
    impostor.trust(&phone);
    // The phone trusts the laptop's key, but the impostor answers at the
    // address it remembers for the laptop.
    phone
        .peers
        .trust(laptop.network.identity().key(), Some(impostor.address()));
    let result = phone
        .network
        .request(laptop.network.local_peer(), ECHO, b"hi".to_vec())
        .await;
    assert_eq!(
        result,
        Err(NetworkError::Unreachable(
            laptop.network.local_peer().clone()
        ))
    );
}

#[tokio::test]
async fn a_caller_is_remembered_at_its_listening_port() {
    let laptop = Device::start().await;
    let phone = Device::start().await;
    laptop.echo();
    // The laptop trusts the phone but has no address for it.
    laptop.peers.trust(phone.network.identity().key(), None);
    phone.trust(&laptop);
    phone.echo();
    phone
        .network
        .request(laptop.network.local_peer(), ECHO, vec![])
        .await
        .unwrap();
    // It can now call the phone back.
    laptop
        .network
        .request(phone.network.local_peer(), ECHO, vec![])
        .await
        .unwrap();
}

fn library() -> InvitedLibrary {
    InvitedLibrary {
        id: "library-1".into(),
        name: "Music".into(),
        inviter: DeviceId(7),
        secret: tape_core::ops::DiscoverySecret([7; 32]),
    }
}

/// A code with the right token but the address of a test device (localhost
/// cannot be encoded).
fn code_for(invitation: &tape_network::pairing::Invitation) -> PairingCode {
    invitation.code
}

#[tokio::test]
async fn pairing_with_the_right_code_exchanges_keys_and_the_library() {
    let laptop = Device::start().await;
    let phone = Device::start().await;
    let mut invitation = laptop
        .network
        .invite(library(), "Laptop", Ipv4Addr::new(192, 168, 1, 20))
        .unwrap();
    assert_eq!(invitation.code.address(), Ipv4Addr::new(192, 168, 1, 20));
    let code = code_for(&invitation);

    let inviter = tokio::spawn(async move {
        let request = invitation.requests.recv().await.unwrap();
        let joined = (request.key, request.name.clone());
        request.accept(DeviceId(8));
        joined
    });
    let joined = phone
        .network
        .join_at(&code, laptop.address(), "Phone")
        .await
        .unwrap();
    let (key, name) = inviter.await.unwrap();

    assert_eq!(key, phone.network.identity().key());
    assert_eq!(name, "Phone");
    assert_eq!(joined.inviter, laptop.network.identity().key());
    assert_eq!(joined.inviter_name, "Laptop");
    assert_eq!(joined.library, library());
    assert_eq!(joined.address, laptop.address());
    assert_eq!(joined.device, DeviceId(8));

    // The invitation is used.
    assert_eq!(
        phone
            .network
            .join_at(&code, laptop.address(), "Phone")
            .await,
        Err(PairingError::WrongCode)
    );
}

/// Exercise the public join path, including the encoded port, on a real
/// local interface. The other tests use localhost so they also run offline.
#[tokio::test]
async fn os_assigned_ports_allow_two_devices_to_pair_using_only_the_code() {
    let Some(address) = tape_network::pairing::private_addresses()
        .into_iter()
        .next()
    else {
        eprintln!("no private LAN interface available; skipping LAN-only pairing check");
        return;
    };
    let laptop = Device::start().await;
    let phone = Device::start().await;
    let port = laptop.network.local_addr().port();
    assert_ne!(port, 0);
    assert_ne!(port, phone.network.local_addr().port());
    let mut invitation = laptop.network.invite(library(), "Laptop", address).unwrap();
    assert_eq!(invitation.code.port(), port);
    let code = invitation.code.to_display();
    assert_eq!(
        code.split('-').map(str::len).collect::<Vec<_>>(),
        vec![4, 4, 4]
    );
    let inviter = tokio::spawn(async move {
        invitation
            .requests
            .recv()
            .await
            .unwrap()
            .accept(DeviceId(8));
    });
    let joined = phone.network.join(&code, "Phone").await.unwrap();
    inviter.await.unwrap();
    assert_eq!(joined.address, SocketAddr::from((address, port)));
    assert_eq!(joined.library, library());
    assert_eq!(joined.inviter, laptop.network.identity().key());
}

#[tokio::test]
async fn a_wrong_code_is_refused_and_three_close_the_invitation() {
    let laptop = Device::start().await;
    let phone = Device::start().await;
    let invitation = laptop
        .network
        .invite(library(), "Laptop", Ipv4Addr::new(10, 0, 0, 2))
        .unwrap();
    let right = code_for(&invitation);
    let wrong = PairingCode::new(
        right.address(),
        right.port(),
        right.token() ^ 1,
        right.length(),
    )
    .unwrap();

    for _ in 0..MAX_ATTEMPTS {
        assert_eq!(
            phone
                .network
                .join_at(&wrong, laptop.address(), "Phone")
                .await,
            Err(PairingError::WrongCode)
        );
    }
    // Even the right code is refused now.
    assert_eq!(
        phone
            .network
            .join_at(&right, laptop.address(), "Phone")
            .await,
        Err(PairingError::WrongCode)
    );
    drop(invitation);
}

#[tokio::test]
async fn a_wrong_code_then_the_right_one_pairs() {
    let laptop = Device::start().await;
    let phone = Device::start().await;
    let mut invitation = laptop
        .network
        .invite(library(), "Laptop", Ipv4Addr::new(10, 0, 0, 2))
        .unwrap();
    let right = code_for(&invitation);
    let wrong = PairingCode::new(
        right.address(),
        right.port(),
        right.token() ^ 1,
        right.length(),
    )
    .unwrap();
    assert_eq!(
        phone
            .network
            .join_at(&wrong, laptop.address(), "Phone")
            .await,
        Err(PairingError::WrongCode)
    );
    let inviter = tokio::spawn(async move {
        invitation
            .requests
            .recv()
            .await
            .unwrap()
            .accept(DeviceId(8));
    });
    phone
        .network
        .join_at(&right, laptop.address(), "Phone")
        .await
        .unwrap();
    inviter.await.unwrap();
}

#[tokio::test]
async fn the_inviting_app_can_decline() {
    let laptop = Device::start().await;
    let phone = Device::start().await;
    let mut invitation = laptop
        .network
        .invite(library(), "Laptop", Ipv4Addr::new(10, 0, 0, 2))
        .unwrap();
    let code = code_for(&invitation);
    let inviter = tokio::spawn(async move {
        invitation.requests.recv().await.unwrap().decline();
    });
    assert_eq!(
        phone
            .network
            .join_at(&code, laptop.address(), "Phone")
            .await,
        Err(PairingError::Declined)
    );
    inviter.await.unwrap();
}

#[tokio::test]
async fn joining_without_an_open_invitation_fails() {
    let laptop = Device::start().await;
    let phone = Device::start().await;
    let invitation = laptop
        .network
        .invite(library(), "Laptop", Ipv4Addr::new(10, 0, 0, 2))
        .unwrap();
    let code = code_for(&invitation);
    laptop.network.cancel_invitation();
    assert_eq!(
        phone
            .network
            .join_at(&code, laptop.address(), "Phone")
            .await,
        Err(PairingError::WrongCode)
    );
}

#[tokio::test]
async fn joining_where_nobody_listens_says_so() {
    let phone = Device::start().await;
    let code = PairingCode::new(Ipv4Addr::new(10, 0, 0, 2), 49152, 5, 12).unwrap();
    // A port nobody listens on.
    let free = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let address = free.local_addr().unwrap();
    drop(free);
    assert_eq!(
        phone.network.join_at(&code, address, "Phone").await,
        Err(PairingError::Unreachable(address))
    );
}

#[tokio::test]
async fn a_device_no_longer_trusted_is_refused_on_its_open_connection() {
    let laptop = Device::start().await;
    let phone = Device::start().await;
    laptop.trust(&phone);
    phone.trust(&laptop);
    laptop.echo();
    phone.echo();
    phone
        .network
        .request(laptop.network.local_peer(), ECHO, b"before".to_vec())
        .await
        .unwrap();
    laptop
        .network
        .request(phone.network.local_peer(), ECHO, b"before".to_vec())
        .await
        .unwrap();

    // The laptop removes the phone; both connections are still open.
    laptop.peers.forget(&phone.network.identity().key());

    // The phone's requests are refused on the same connection...
    assert_eq!(
        phone
            .network
            .request(laptop.network.local_peer(), ECHO, b"after".to_vec())
            .await,
        Err(NetworkError::Unreachable(
            laptop.network.local_peer().clone()
        ))
    );
    // ...and the laptop no longer uses its connection to the phone.
    assert_eq!(
        laptop
            .network
            .request(phone.network.local_peer(), ECHO, b"after".to_vec())
            .await,
        Err(NetworkError::Unreachable(
            phone.network.local_peer().clone()
        ))
    );
}

#[tokio::test]
async fn silent_connections_do_not_block_trusted_devices() {
    let laptop = Device::start().await;
    let phone = Device::start().await;
    laptop.trust(&phone);
    phone.trust(&laptop);
    laptop.echo();
    // Connections that never start a handshake.
    let mut silent = Vec::new();
    for _ in 0..50 {
        silent.push(
            tokio::net::TcpStream::connect(laptop.address())
                .await
                .unwrap(),
        );
    }
    tokio::time::timeout(
        Duration::from_secs(5),
        phone
            .network
            .request(laptop.network.local_peer(), ECHO, b"hi".to_vec()),
    )
    .await
    .expect("not blocked")
    .unwrap();
    drop(silent);
}

/// A paused device accepts no connection; resumed, it listens on a new port
/// that it also advertises to the devices it calls.
#[tokio::test]
async fn a_paused_device_refuses_connections_and_resumes_on_its_current_port() {
    let laptop = Device::start().await;
    let phone = Device::start().await;
    laptop.trust(&phone);
    phone.trust(&laptop);
    laptop.echo();
    phone.echo();
    let old = phone.address();

    phone.network.pause().await;
    phone.network.pause().await;
    let refused = tokio::net::TcpStream::connect(old).await.unwrap_err();
    assert_eq!(refused.kind(), std::io::ErrorKind::ConnectionRefused);
    assert_eq!(
        laptop
            .network
            .request(phone.network.local_peer(), ECHO, b"hi".to_vec())
            .await,
        Err(NetworkError::Unreachable(
            phone.network.local_peer().clone()
        ))
    );

    phone.network.resume().await.unwrap();
    let port = phone.network.local_addr().port();
    phone.network.resume().await.unwrap();
    assert_eq!(phone.network.local_addr().port(), port);

    // The phone's own request tells the laptop its current port...
    phone
        .network
        .ping(laptop.network.local_peer())
        .await
        .unwrap();
    let remembered = laptop.peers.addresses(phone.network.local_peer());
    assert_eq!(remembered.first().map(SocketAddr::port), Some(port));
    // ...which is all the laptop needs to call it back.
    let reply = laptop
        .network
        .request(phone.network.local_peer(), ECHO, b"hi".to_vec())
        .await
        .unwrap();
    assert!(reply.ends_with(b": hi"));
}
