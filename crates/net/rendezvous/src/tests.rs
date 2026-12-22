use std::net::SocketAddr;
use std::sync::Mutex;

use super::*;
use tape_network::pairing::{MAX_ATTEMPTS, private_addresses};
use tape_network::{Network, NetworkError, Protocol};
use tokio::net::TcpStream;

const SHARE: Operation = Operation(true);
const JOIN: Operation = Operation(false);
const ECHO: Protocol = Protocol("echo/0");

/// A phone whose links are all loopback addresses.
#[derive(Default)]
struct Phone {
    links: Mutex<Vec<(u64, Link)>>,
    refuse: bool,
}

impl NativeLinks for Phone {
    fn open_link(&self, id: u64, link: Link, reply: Arc<LinkReply>) -> Result<(), LinkError> {
        if self.refuse {
            reply.failed("Allow nearby devices".into());
            return Ok(());
        }
        self.links.lock().unwrap().push((id, link));
        // The access points: not the sender's own loopback address.
        reply.opened(Some("127.0.0.2".into()));
        Ok(())
    }

    fn close_link(&self, id: u64) -> Result<(), LinkError> {
        self.links.lock().unwrap().retain(|(open, _)| *open != id);
        Ok(())
    }
}

fn device(platform: Platform, port: u16) -> (Rendezvous, Arc<Phone>) {
    let phone = Arc::new(Phone::default());
    let native = Some(phone.clone() as Arc<dyn NativeLinks>);
    (
        Rendezvous {
            platform,
            native,
            port,
        },
        phone,
    )
}

/// Listening for `code` alone, on loopback.
async fn host(code: &Code) -> (SocketAddr, tokio::task::JoinHandle<Result<Session, Error>>) {
    let listener = channel::listen(Ipv4Addr::LOCALHOST, 0).await.unwrap();
    let address = listener.local_addr().unwrap();
    let code = code.clone();
    let expires = Instant::now() + INVITATION_LIFETIME;
    let task = tokio::spawn(async move {
        let (channel, _) = channel::accept(listener, &code, expires).await?;
        Ok(Session::start(code.operation(), channel, None, |_| ()).0)
    });
    (address, task)
}

async fn guest(address: SocketAddr, code: &Code) -> Result<Session, Error> {
    let tcp = TcpStream::connect(address).await?;
    let channel = channel::authenticate(tcp, code).await?;
    Ok(Session::start(code.operation(), channel, None, |_| ()).0)
}

#[tokio::test]
async fn a_session_is_isolated_and_the_code_works_once() {
    let code = Code::generate(Platform::Linux, SHARE);
    let (address, host) = host(&code).await;
    let guest_session = guest(address, &code).await.unwrap();
    let host = host.await.unwrap().unwrap();
    assert_eq!(host.operation, SHARE);
    assert_eq!(host.network.local_peer(), &guest_session.peer);
    assert_eq!(guest_session.network.local_peer(), &host.peer);
    assert!(matches!(
        guest_session
            .network
            .request(&guest_session.peer, Protocol("tape.replication/0"), vec![])
            .await,
        Err(NetworkError::NoHandler { .. })
    ));
    assert!(guest(address, &code).await.is_err());
}

#[tokio::test]
async fn another_operation_or_code_spends_the_guesses() {
    let code = Code::generate(Platform::Linux, SHARE);
    let (address, host) = host(&code).await;
    for _ in 0..MAX_ATTEMPTS {
        let wrong = Code::generate(Platform::Linux, JOIN);
        assert!(guest(address, &wrong).await.is_err());
    }
    assert!(matches!(host.await.unwrap(), Err(Error::Refused)));
}

#[tokio::test]
async fn unfinished_connections_spend_nothing_and_do_not_block() {
    let code = Code::generate(Platform::Linux, SHARE);
    let (address, host) = host(&code).await;
    for _ in 0..MAX_ATTEMPTS {
        drop(TcpStream::connect(address).await.unwrap());
    }
    let _silent = TcpStream::connect(address).await.unwrap();
    let (a, b) = tokio::join!(guest(address, &code), guest(address, &code));
    assert!(a.is_ok() ^ b.is_ok());
    let host = host.await.unwrap().unwrap();
    assert_eq!(host.peer, *a.or(b).unwrap().network.local_peer());
}

#[tokio::test]
async fn sessions_do_not_reach_each_other() {
    let ((a, b), (_c, d)) = tokio::join!(testing::sessions(SHARE), testing::sessions(SHARE));
    let _listener = a.network.listen(ECHO);
    assert!(matches!(
        d.network.request(&d.peer, ECHO, vec![]).await,
        Err(NetworkError::NoHandler { .. })
    ));
    assert!(matches!(
        b.network.ping(&d.peer).await,
        Err(NetworkError::Unreachable(_))
    ));
}

/// Shares one request with `receiver`, and gives the transports it tried.
async fn meet(sender: &Rendezvous, receiver: &Rendezvous) -> Vec<Transport> {
    let invitation = sender.invite(SHARE);
    let code = Code::parse(&invitation.code().display()).unwrap();
    let tried = Mutex::new(Vec::new());
    let send = async {
        let (session, mut requests) = invitation
            .accept_with(|_| (), |net| net.listen(ECHO))
            .await
            .unwrap();
        requests.recv().await.unwrap().respond(vec![1]);
        let mut peers = session.network.peers();
        let _ = peers.wait_for(|peers| peers.is_empty()).await;
    };
    let receive = async {
        let session = receiver
            .connect(&code, |transport| tried.lock().unwrap().push(transport))
            .await
            .unwrap();
        let reply = session.network.request(&session.peer, ECHO, vec![]).await;
        assert_eq!(reply.unwrap(), [1]);
    };
    timeout(Duration::from_secs(30), async {
        tokio::join!(send, receive);
    })
    .await
    .unwrap();
    tried.into_inner().unwrap()
}

/// Passes without testing on a machine with no private IPv4 address.
#[tokio::test]
async fn devices_on_one_network_find_each_other_and_stay_on_it() {
    if private_addresses().is_empty() {
        return;
    }
    let computer = Rendezvous::new(None);
    let tried = meet(&computer, &computer).await;
    assert_eq!(tried, [Transport::Lan]);
    let (android, phone) = device(Platform::Android, 42901);
    let (other, _) = device(Platform::Android, 42902);
    assert_eq!(meet(&android, &other).await, [Transport::Lan]);
    // Closed with the session, on the task that ends it.
    timeout(Duration::from_secs(5), async {
        while !phone.links.lock().unwrap().is_empty() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
}

/// The two ends of a hotspot, without a network in common. Only Linux has
/// the access point's address, 127.0.0.2, without setting it up.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn either_end_may_open_the_access_point() {
    let expires = Instant::now() + INVITATION_LIFETIME;
    let code = Code::generate(Platform::Apple, SHARE);
    let (phone, links) = device(Platform::Android, 42903);
    let native = phone.native.as_ref();
    let notices = Mutex::new(Vec::new());
    let (opened, joined) = tokio::join!(
        hotspot::accept(native, &code, phone.port, expires),
        hotspot::connect_when_open(native, &code, phone.port, |notice| notices
            .lock()
            .unwrap()
            .push(notice)),
    );
    let ((opened, link), (joined, other)) = (opened.unwrap(), joined.unwrap());
    assert_eq!(opened.local, joined.remote);
    assert_eq!(notices.into_inner().unwrap(), [Notice::Joining]);
    {
        // The guest stopped waiting for the signal once it was given.
        let links = links.links.lock().unwrap();
        assert_eq!(links.len(), 2);
        assert!(links.iter().any(|(_, link)| matches!(
            link,
            Link::HostHotspot { signal: Some(signal), .. } if *signal == code.signal()
        )));
    }
    drop((link, other));
    assert!(links.links.lock().unwrap().is_empty());
}

#[tokio::test]
async fn an_attempt_does_not_close_the_next_one() {
    let phone = Arc::new(Phone::default());
    let native = phone.clone() as Arc<dyn NativeLinks>;
    let code = Code::generate(Platform::Android, SHARE);
    let (first, _) = hotspot::open(Some(&native), &code, None).await.unwrap();
    let (second, _) = hotspot::open(Some(&native), &code, None).await.unwrap();
    drop(first);
    assert_eq!(phone.links.lock().unwrap().len(), 1);
    drop(second);
    assert!(phone.links.lock().unwrap().is_empty());
}

/// Passes without testing on a machine with no private IPv4 address.
#[tokio::test]
async fn a_sender_closes_what_it_did_not_need_and_says_what_is_missing() {
    if private_addresses().is_empty() {
        return;
    }
    let (receiver, _) = device(Platform::Android, 42907);
    for refuse in [false, true] {
        let phone = Arc::new(Phone {
            refuse,
            ..Phone::default()
        });
        let sender = Rendezvous {
            platform: Platform::Android,
            native: Some(phone.clone()),
            port: 42906,
        };
        let invitation = sender.invite(SHARE);
        let code = invitation.code().clone();
        let notices = Mutex::new(Vec::new());
        let (sent, received) = tokio::join!(
            invitation.accept_with(|notice| notices.lock().unwrap().push(notice), |_| ()),
            receiver.connect(&code, |_| ()),
        );
        assert!(sent.is_ok() && received.is_ok());
        assert!(phone.links.lock().unwrap().is_empty());
        let missing = Notice::Limited(Some("Allow nearby devices".into()));
        let expected = if refuse { vec![missing] } else { vec![] };
        assert_eq!(notices.into_inner().unwrap(), expected);
    }
}

#[tokio::test]
async fn a_refused_link_says_why() {
    let phone = Arc::new(Phone {
        refuse: true,
        ..Phone::default()
    });
    let code = Code::generate(Platform::Android, SHARE);
    let native = phone as Arc<dyn NativeLinks>;
    let error = hotspot::connect(Some(&native), &code, 42904).await.err();
    assert_eq!(error, Some(Error::Link("Allow nearby devices".into())));
}

/// Bluetooth is off, then on: the first two attempts fail, the next hears
/// nothing.
#[derive(Default)]
struct Deaf(Mutex<Vec<Arc<LinkReply>>>, std::sync::atomic::AtomicU32);

impl NativeLinks for Deaf {
    fn open_link(&self, _: u64, _: Link, reply: Arc<LinkReply>) -> Result<(), LinkError> {
        if self.1.fetch_add(1, std::sync::atomic::Ordering::Relaxed) < 2 {
            reply.failed("Turn on Bluetooth".into());
        } else {
            self.0.lock().unwrap().push(reply);
        }
        Ok(())
    }

    fn close_link(&self, _: u64) -> Result<(), LinkError> {
        Ok(())
    }
}

#[tokio::test(start_paused = true)]
async fn a_sender_says_when_it_lacks_bluetooth_and_when_it_has_it() {
    let code = Code::generate(Platform::Apple, SHARE);
    let native = Arc::new(Deaf::default()) as Arc<dyn NativeLinks>;
    let notices = Mutex::new(Vec::new());
    let guest = hotspot::connect_when_open(Some(&native), &code, 42905, |notice| {
        notices.lock().unwrap().push(notice)
    });
    assert!(timeout(Duration::from_secs(60), guest).await.is_err());
    assert_eq!(
        notices.into_inner().unwrap(),
        [
            Notice::Limited(Some("Turn on Bluetooth".into())),
            Notice::Limited(None)
        ]
    );
}

/// Hears the signal at once, then learns that Apple's link is refused. The
/// access point never answers.
#[derive(Default)]
struct Joins(Mutex<Vec<Arc<LinkReply>>>);

impl NativeLinks for Joins {
    fn open_link(&self, _: u64, link: Link, reply: Arc<LinkReply>) -> Result<(), LinkError> {
        match link {
            Link::ApplePeer { .. } => {
                tokio::spawn(async move {
                    tokio::time::sleep(Duration::from_secs(5)).await;
                    reply.failed("Allow the local network".into());
                });
            }
            Link::JoinHotspot { .. } => self.0.lock().unwrap().push(reply),
            _ => reply.opened(None),
        }
        Ok(())
    }

    fn close_link(&self, _: u64) -> Result<(), LinkError> {
        Ok(())
    }
}

#[tokio::test(start_paused = true)]
async fn a_sender_that_joins_no_longer_says_what_is_missing() {
    let sender = Rendezvous {
        platform: Platform::Apple,
        native: Some(Arc::new(Joins::default())),
        port: 42908,
    };
    let notices = Mutex::new(Vec::new());
    let accepting = sender
        .invite(SHARE)
        .accept_with(|notice| notices.lock().unwrap().push(notice), |_| ());
    assert!(timeout(Duration::from_secs(20), accepting).await.is_err());
    assert_eq!(notices.into_inner().unwrap(), [Notice::Joining]);
}
