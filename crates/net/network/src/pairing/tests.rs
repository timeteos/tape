use super::*;

#[test]
fn welcome_messages_round_trip() {
    let library = InvitedLibrary {
        id: "lib-1".into(),
        name: "Musique é".into(),
        inviter: DeviceId(u64::MAX - 1),
        secret: tape_core::ops::DiscoverySecret([7; 32]),
    };
    let welcome = encode_welcome(&library, "Laptop", DeviceId(3));
    assert_eq!(
        decode_welcome(&welcome),
        Some((library, "Laptop".to_owned(), DeviceId(3)))
    );
    // Truncated, or followed by anything: refused.
    assert_eq!(decode_welcome(&welcome[..welcome.len() - 1]), None);
    assert_eq!(decode_welcome(&[welcome.as_slice(), &[0]].concat()), None);
    assert_eq!(decode_welcome(&[1, 0]), None);
    assert_eq!(decode_welcome(&[]), None);
}

#[tokio::test]
async fn an_expired_invitation_is_refused() {
    use crate::identity::Identity;
    use crate::lan::{LanConfig, MemoryPeers};

    let config = LanConfig::default();
    let start = || async {
        LanNetwork::start(
            Identity::generate().unwrap(),
            Arc::new(MemoryPeers::new()),
            config.clone(),
        )
        .await
        .unwrap()
    };
    let laptop = start().await;
    let phone = start().await;
    let library = InvitedLibrary {
        id: "l".into(),
        name: "Music".into(),
        inviter: DeviceId(1),
        secret: tape_core::ops::DiscoverySecret([7; 32]),
    };
    let invitation = laptop
        .invite(library, "Laptop", Ipv4Addr::new(10, 0, 0, 2))
        .unwrap();
    lock(&laptop.inner().pairing.open).as_mut().unwrap().expires = Instant::now();
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, laptop.local_addr().port()));
    assert_eq!(
        phone.join_at(&invitation.code, address, "Phone").await,
        Err(PairingError::WrongCode)
    );
    assert!(lock(&laptop.inner().pairing.open).is_none());
}

#[tokio::test]
async fn a_disconnect_before_the_first_reply_is_a_protocol_error_not_a_wrong_code() {
    use crate::identity::Identity;
    use crate::lan::{LanConfig, MemoryPeers};
    use tokio::net::TcpListener;
    use tokio_rustls::TlsAcceptor;

    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let (tcp, _) = listener.accept().await.unwrap();
        let acceptor = TlsAcceptor::from(Arc::new(tls::server_config().unwrap()));
        let mut tls = acceptor.accept(tcp).await.unwrap();
        let _ = read_frame(&mut tls).await;
        // Disconnect without sending an empty refusal frame.
        let _ = tls.shutdown().await;
    });

    let phone = LanNetwork::start(
        Identity::generate().unwrap(),
        Arc::new(MemoryPeers::new()),
        LanConfig::default(),
    )
    .await
    .unwrap();
    let code = PairingCode::new(Ipv4Addr::new(10, 0, 0, 2), address.port(), 7, 12).unwrap();
    let result = phone.join_at(&code, address, "Phone").await;
    server.await.unwrap();
    assert!(
        matches!(result, Err(PairingError::Protocol(_))),
        "expected Protocol error on abrupt disconnect, got {result:?}"
    );
}

/// The invitation state under interleaved exchanges, without a network.
mod invitation {
    use super::*;

    fn open(host: &Host) -> u64 {
        let library = InvitedLibrary {
            id: "l".into(),
            name: "Music".into(),
            inviter: DeviceId(1),
            secret: tape_core::ops::DiscoverySecret([7; 32]),
        };
        let (requests, _) = mpsc::channel(1);
        host.open("CODE".into(), library, "Laptop".into(), requests)
    }

    fn attempts_left(host: &Host) -> Option<u8> {
        lock(&host.open).as_ref().map(|open| open.attempts_left)
    }

    #[test]
    fn concurrent_guesses_share_the_attempts_and_the_last_may_succeed() {
        let host = Host::default();
        let generation = open(&host);
        // Five exchanges start before any guess is checked.
        let turns: Vec<Turn> = (0..5).map(|_| host.take_turn().unwrap()).collect();
        let reserved: Vec<bool> = turns
            .iter()
            .take(MAX_ATTEMPTS as usize)
            .map(|turn| host.reserve_attempt(turn.generation))
            .collect();
        assert_eq!(reserved, [true; MAX_ATTEMPTS as usize]);
        // The third guess was right: it can still claim.
        assert!(host.claim(generation).is_some());
        // The others find nothing left.
        assert!(!host.reserve_attempt(turns[3].generation));
        assert!(host.claim(generation).is_none());
        assert!(host.take_turn().is_none());
    }

    #[test]
    fn a_guess_beyond_the_attempts_closes_the_invitation() {
        let host = Host::default();
        let generation = open(&host);
        for _ in 0..MAX_ATTEMPTS {
            assert!(host.reserve_attempt(generation));
        }
        assert!(!host.reserve_attempt(generation));
        assert_eq!(attempts_left(&host), None);
        assert!(host.claim(generation).is_none());
    }

    #[test]
    fn only_one_right_guess_claims_the_invitation() {
        let host = Host::default();
        let generation = open(&host);
        let first = host.take_turn().unwrap();
        let second = host.take_turn().unwrap();
        assert!(host.reserve_attempt(first.generation));
        assert!(host.reserve_attempt(second.generation));
        assert!(host.claim(first.generation).is_some());
        assert!(host.claim(second.generation).is_none());
        assert!(!host.close(Some(generation)));
    }

    #[test]
    fn an_exchange_started_on_a_replaced_invitation_cannot_touch_the_new_one() {
        let host = Host::default();
        let old = open(&host);
        let turn = host.take_turn().unwrap();
        let new = open(&host);
        assert_ne!(old, new);
        assert!(!host.reserve_attempt(turn.generation));
        assert!(host.claim(turn.generation).is_none());
        // Closing the old one by id leaves the new one open, untouched.
        assert!(!host.close(Some(old)));
        assert_eq!(attempts_left(&host), Some(MAX_ATTEMPTS));
        assert_eq!(host.take_turn().unwrap().generation, new);
    }

    #[test]
    fn cancelling_or_expiring_during_an_exchange_stops_it() {
        let host = Host::default();
        open(&host);
        let turn = host.take_turn().unwrap();
        host.close(None);
        assert!(!host.reserve_attempt(turn.generation));

        let generation = open(&host);
        let turn = host.take_turn().unwrap();
        lock(&host.open).as_mut().unwrap().expires = Instant::now();
        assert!(!host.reserve_attempt(turn.generation));
        assert_eq!(attempts_left(&host), None);
        assert!(host.claim(generation).is_none());
    }
}

#[test]
fn private_addresses_are_private() {
    for address in private_addresses() {
        assert!(pairing_code::encode_address(address).is_ok(), "{address}");
    }
}
