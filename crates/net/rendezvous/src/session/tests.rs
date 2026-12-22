use super::*;
use tokio::io::DuplexStream;
use tokio::net::{TcpListener, TcpStream};

const ECHO: Protocol = Protocol("test.echo/0");
const OTHER: Protocol = Protocol("test.other/0");

fn alice() -> PeerId {
    "alice".into()
}

fn bob() -> PeerId {
    "bob".into()
}

/// A small pipe, so frames never fit in it whole.
fn pair() -> (SessionNetwork, SessionNetwork) {
    let (a, b) = tokio::io::duplex(64);
    (
        SessionNetwork::new(a, alice(), bob()),
        SessionNetwork::new(b, bob(), alice()),
    )
}

/// Alice's network, and the raw stream of the other side.
fn half() -> (SessionNetwork, DuplexStream) {
    let (a, b) = tokio::io::duplex(1024);
    (SessionNetwork::new(a, alice(), bob()), b)
}

async fn tcp_pair() -> (TcpStream, TcpStream) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let (a, b) = tokio::join!(TcpStream::connect(address), listener.accept());
    (a.unwrap(), b.unwrap().0)
}

/// Answer every request with its own payload, all at the same time.
fn echo(network: &SessionNetwork) {
    let mut requests = network.listen(ECHO);
    tokio::spawn(async move {
        while let Some(request) = requests.recv().await {
            let payload = request.payload().to_vec();
            request.respond(payload);
        }
    });
}

fn head(kind: u8, id: u64, protocol: &str, payload_len: u32) -> Vec<u8> {
    let mut bytes = vec![kind];
    bytes.extend(id.to_be_bytes());
    bytes.push(protocol.len() as u8);
    bytes.extend(payload_len.to_be_bytes());
    bytes.extend(protocol.as_bytes());
    bytes
}

async fn assert_lost(network: &SessionNetwork) {
    network
        .peers()
        .wait_for(|peers| peers.is_empty())
        .await
        .unwrap();
    assert_eq!(
        network.request(&bob(), ECHO, vec![]).await,
        Err(NetworkError::Unreachable(bob()))
    );
    assert!(network.listen(ECHO).recv().await.is_none());
}

#[tokio::test(start_paused = true)]
async fn requests_and_pings_reach_the_only_peer() {
    let (a, b) = pair();
    let mut requests = b.listen(ECHO);
    assert_eq!(a.local_peer(), &alice());
    assert_eq!(*a.peers().borrow(), BTreeSet::from([bob()]));

    let serve = async {
        let request = requests.recv().await.unwrap();
        assert_eq!(request.from(), &alice());
        assert_eq!(request.payload(), b"hello");
        request.respond(b"hi".to_vec());
    };
    let peer = bob();
    let (response, ()) = tokio::join!(a.request(&peer, ECHO, b"hello".to_vec()), serve);
    assert_eq!(response, Ok(b"hi".to_vec()));
    a.ping(&bob()).await.unwrap();

    let stranger = PeerId::from("carol");
    assert_eq!(
        a.request(&stranger, ECHO, vec![]).await,
        Err(NetworkError::Unreachable(stranger.clone()))
    );
    assert_eq!(
        a.ping(&stranger).await,
        Err(NetworkError::Unreachable(stranger))
    );
}

#[tokio::test(start_paused = true)]
async fn protocols_without_a_listener_have_no_handler() {
    let (a, b) = pair();
    let no_handler = |protocol| {
        Err(NetworkError::NoHandler {
            peer: bob(),
            protocol,
        })
    };
    echo(&b);
    assert_eq!(a.request(&bob(), OTHER, vec![]).await, no_handler(OTHER));
    drop(b.listen(ECHO));
    assert_eq!(a.request(&bob(), ECHO, vec![]).await, no_handler(ECHO));
}

/// More requests than slots, larger than the pipe, both ways at once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn both_sides_send_requests_at_the_same_time() {
    let (a, b) = pair();
    echo(&a);
    echo(&b);
    let mut calls = tokio::task::JoinSet::new();
    for n in 0..MAX_REQUESTS as u8 * 4 {
        for (network, peer) in [(a.clone(), bob()), (b.clone(), alice())] {
            calls.spawn(async move {
                let payload = vec![n; 5_000];
                assert_eq!(
                    network.request(&peer, ECHO, payload.clone()).await,
                    Ok(payload)
                );
            });
        }
    }
    while let Some(call) = calls.join_next().await {
        call.unwrap();
    }
}

#[tokio::test(start_paused = true)]
async fn answers_can_come_in_another_order() {
    let (a, b) = pair();
    let mut requests = b.listen(ECHO);
    let serve = async {
        let first = requests.recv().await.unwrap();
        let second = requests.recv().await.unwrap();
        for request in [second, first] {
            let payload = request.payload().to_vec();
            request.respond(payload);
        }
    };
    let peer = bob();
    let (one, two, ()) = tokio::join!(
        a.request(&peer, ECHO, vec![1]),
        a.request(&peer, ECHO, vec![2]),
        serve
    );
    assert_eq!((one, two), (Ok(vec![1]), Ok(vec![2])));
}

#[tokio::test(start_paused = true)]
async fn an_unanswered_request_times_out_and_is_cancelled() {
    let (a, b) = pair();
    let mut requests = b.listen(ECHO);
    let peer = bob();
    // Every slot, so the last request only works if they are given back.
    let mut calls = tokio::task::JoinSet::new();
    for _ in 0..MAX_REQUESTS {
        let (a, peer) = (a.clone(), peer.clone());
        calls.spawn(async move { a.request(&peer, ECHO, vec![]).await });
    }
    let mut held = Vec::new();
    for _ in 0..MAX_REQUESTS {
        held.push(requests.recv().await.unwrap());
    }
    let started = Instant::now();
    while let Some(result) = calls.join_next().await {
        assert_eq!(result.unwrap(), Err(NetworkError::Timeout(bob())));
    }
    assert!(started.elapsed() <= REQUEST_TIMEOUT + Duration::from_secs(1));
    for request in &mut held {
        request.cancelled().await;
    }
    echo(&b);
    assert_eq!(a.request(&peer, ECHO, vec![7]).await, Ok(vec![7]));
}

#[tokio::test(start_paused = true)]
async fn dropping_a_request_future_cancels_it() {
    let (a, b) = pair();
    let mut requests = b.listen(ECHO);
    let peer = bob();
    let mut request = tokio::select! {
        _ = a.request(&peer, ECHO, vec![]) => unreachable!("nobody answers"),
        request = requests.recv() => request.unwrap(),
    };
    request.cancelled().await;
}

#[tokio::test(start_paused = true)]
async fn a_dropped_request_fails_without_waiting() {
    let (a, b) = pair();
    let mut requests = b.listen(ECHO);
    let started = Instant::now();
    let peer = bob();
    let (result, ()) = tokio::join!(a.request(&peer, ECHO, vec![]), async {
        drop(requests.recv().await);
    });
    assert_eq!(result, Err(NetworkError::Timeout(bob())));
    assert!(started.elapsed() < Duration::from_secs(1));
}

#[tokio::test]
async fn oversized_messages_fail_without_ending_the_session() {
    let (a, b) = tokio::io::duplex(1 << 20);
    let a = SessionNetwork::new(a, alice(), bob());
    let b = SessionNetwork::new(b, bob(), alice());
    let mut requests = b.listen(OTHER);
    let too_large = || vec![0; MAX_MESSAGE_BYTES + 1];
    let timed_out = Err(NetworkError::Timeout(bob()));
    assert_eq!(a.request(&bob(), OTHER, too_large()).await, timed_out);
    let peer = bob();
    let (result, ()) = tokio::join!(a.request(&peer, OTHER, vec![]), async {
        requests.recv().await.unwrap().respond(too_large());
    });
    assert_eq!(result, timed_out);

    echo(&b);
    let largest = vec![1; MAX_MESSAGE_BYTES];
    assert!(a.request(&bob(), ECHO, largest.clone()).await == Ok(largest));
}

#[tokio::test(start_paused = true)]
async fn the_last_clone_dropped_closes_both_sides() {
    let (a, b) = pair();
    let mut a_requests = a.listen(ECHO);
    let mut b_requests = b.listen(ECHO);
    let clone = b.clone();
    drop(b);
    a.ping(&bob()).await.unwrap();

    let caller = a.clone();
    let call = tokio::spawn(async move { caller.request(&bob(), ECHO, vec![]).await });
    let _held = b_requests.recv().await.unwrap();
    let started = Instant::now();
    drop(clone);
    assert_eq!(call.await.unwrap(), Err(NetworkError::Timeout(bob())));
    assert!(started.elapsed() < Duration::from_secs(1));
    assert!(b_requests.recv().await.is_none());
    assert!(a_requests.recv().await.is_none());
    assert_lost(&a).await;
}

#[tokio::test(start_paused = true)]
async fn an_answer_given_before_closing_arrives() {
    let (a, b) = pair();
    let mut requests = b.listen(ECHO);
    let peer = bob();
    let (response, ()) = tokio::join!(a.request(&peer, ECHO, vec![]), async {
        let request = requests.recv().await.unwrap();
        request.respond(vec![9; 5_000]);
        drop(b);
    });
    assert_eq!(response, Ok(vec![9; 5_000]));
}

/// Aborts a relay between the devices when dropped, like Swift's.
struct Relay(AbortHandle);

impl Drop for Relay {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// The link both devices talk over closes only after the last answer.
#[tokio::test(start_paused = true)]
async fn an_answer_given_before_closing_crosses_the_link() {
    let (a, mut near) = tokio::io::duplex(64);
    let (b, mut far) = tokio::io::duplex(64);
    let relay = tokio::spawn(async move {
        let _ = tokio::io::copy_bidirectional(&mut near, &mut far).await;
    });
    let a = SessionNetwork::new(a, alice(), bob());
    let link: Held = Box::new(Relay(relay.abort_handle()));
    let (b, ()) = SessionNetwork::start(b, bob(), alice(), Some(link), |_| ());
    let mut requests = b.listen(ECHO);
    let peer = bob();
    let (response, ()) = tokio::join!(a.request(&peer, ECHO, vec![]), async {
        let request = requests.recv().await.unwrap();
        request.respond(vec![9; 5_000]);
        drop(b);
    });
    assert!(response == Ok(vec![9; 5_000]), "answer lost");
    drop(a);
    assert!(relay.await.is_ok(), "the link closed first");
}

/// Closing TCP with unread bytes resets it, which would lose the answer.
#[tokio::test]
async fn an_answer_survives_bytes_that_arrive_while_closing() {
    const ANSWER: usize = 1 << 20;
    let (a, mut peer) = tcp_pair().await;
    let a = SessionNetwork::new(a, alice(), bob());
    let mut requests = a.listen(ECHO);
    peer.write_all(&head(0, 0, ECHO.0, 0)).await.unwrap();
    requests.recv().await.unwrap().respond(vec![9; ANSWER]);
    drop(a);

    // More than the socket buffers hold, so it must be read while closing.
    let (mut reader, mut writer) = peer.split();
    let more = vec![0; 16 << 20];
    let (sent, answer) = tokio::join!(writer.write_all(&more), async {
        tokio::time::sleep(Duration::from_millis(100)).await;
        let answer = read_frame(&mut reader).await?;
        assert_eq!(reader.read(&mut [0]).await?, 0);
        io::Result::Ok(answer)
    });
    sent.unwrap();
    assert!(answer.unwrap().payload == vec![9; ANSWER]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_answer_survives_closing_during_simultaneous_requests() {
    for _ in 0..20 {
        let (a, b) = tcp_pair().await;
        let a = SessionNetwork::new(a, alice(), bob());
        let b = SessionNetwork::new(b, bob(), alice());
        let mut requests = a.listen(ECHO);
        let peer = alice();
        let answered = b.request(&peer, ECHO, vec![]);
        // Still arriving when Alice closes.
        let mut others = tokio::task::JoinSet::new();
        let (answer, ()) = tokio::join!(answered, async {
            let request = requests.recv().await.unwrap();
            for _ in 0..MAX_REQUESTS - 1 {
                let b = b.clone();
                others.spawn(async move { b.request(&alice(), OTHER, vec![1; 1 << 20]).await });
            }
            request.respond(vec![9; 1 << 20]);
            drop(a);
        });
        assert!(answer == Ok(vec![9; 1 << 20]), "answer lost");
    }
}

#[tokio::test(start_paused = true)]
async fn an_answer_is_read_after_writing_fails() {
    let (reader, mut answers) = tokio::io::duplex(1024);
    let (writer, broken) = tokio::io::duplex(1024);
    drop(broken);
    let a = SessionNetwork::new(tokio::io::join(reader, writer), alice(), bob());
    let peer = bob();
    let (response, ()) = tokio::join!(a.request(&peer, ECHO, vec![]), async {
        // By then the write has failed.
        tokio::time::sleep(Duration::from_secs(1)).await;
        answers.write_all(&head(3, 0, "", 0)).await.unwrap();
    });
    assert_eq!(response, Ok(vec![]));
}

/// A peer that never closes cannot hold the connection open.
#[tokio::test(start_paused = true)]
async fn closing_stops_waiting_for_the_peer() {
    let (a, mut stream) = half();
    let started = Instant::now();
    drop(a);
    assert_eq!(stream.read(&mut [0]).await.unwrap(), 0);
    while stream.write_all(&[0; 64]).await.is_ok() {
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(started.elapsed().as_secs(), CLOSE_TIMEOUT.as_secs());
}

#[tokio::test(start_paused = true)]
async fn losing_the_connection_cancels_the_peers_requests() {
    let (a, mut stream) = half();
    let mut requests = a.listen(ECHO);
    stream.write_all(&head(0, 0, ECHO.0, 0)).await.unwrap();
    let mut request = requests.recv().await.unwrap();
    drop(stream);
    request.cancelled().await;
    assert_lost(&a).await;
}

#[tokio::test(start_paused = true)]
async fn a_peer_that_stops_reading_is_dropped() {
    let (a, _stream) = half();
    let started = Instant::now();
    let result = a.request(&bob(), ECHO, vec![0; 5_000]).await;
    assert_eq!(result, Err(NetworkError::Timeout(bob())));
    assert_eq!(started.elapsed().as_secs(), STALL_TIMEOUT.as_secs());
    assert_lost(&a).await;
}

#[tokio::test(start_paused = true)]
async fn a_peer_may_read_slowly() {
    let (a, mut stream) = half();
    let peer = bob();
    let (response, ()) = tokio::join!(a.request(&peer, ECHO, vec![0; 3_000]), async {
        tokio::time::sleep(Duration::from_secs(20)).await;
        let sent = HEADER_BYTES + ECHO.0.len() + 3_000;
        stream.read_exact(&mut vec![0; sent]).await.unwrap();
        stream.write_all(&head(3, 0, "", 0)).await.unwrap();
    });
    assert_eq!(response, Ok(vec![]));
}

#[tokio::test(start_paused = true)]
async fn invalid_frames_end_the_session() {
    let too_many: Vec<u8> = (0..=MAX_REQUESTS as u64)
        .flat_map(|id| head(0, id, OTHER.0, 0))
        .collect();
    for bytes in [
        head(6, 0, "", 0),
        head(0, 0, ECHO.0, MAX_MESSAGE_BYTES as u32 + 1),
        [head(0, 0, OTHER.0, 0), head(0, 0, OTHER.0, 0)].concat(),
        too_many,
    ] {
        let (a, mut stream) = half();
        // Held, so the requests stay unanswered.
        let _requests = a.listen(OTHER);
        stream.write_all(&bytes).await.unwrap();
        assert_lost(&a).await;
    }
}
