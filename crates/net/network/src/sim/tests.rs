use super::*;

const ECHO: Protocol = Protocol("test.echo/1");

fn serve_echo(node: &SimNode) {
    let mut incoming = node.listen(ECHO);
    tokio::spawn(async move {
        while let Some(request) = incoming.recv().await {
            let payload = request.payload().to_vec();
            request.respond(payload);
        }
    });
}

#[tokio::test]
async fn requests_reach_the_listener_and_come_back() {
    let net = SimNetwork::new(1, SimConfig::RELIABLE);
    let a = net.add_node("a");
    let b = net.add_node("b");
    serve_echo(&b);

    let response = a.request(&"b".into(), ECHO, b"hi".to_vec()).await;
    assert_eq!(response.unwrap(), b"hi");
    assert_eq!(*a.peers().borrow(), BTreeSet::from(["b".into()]));
}

#[tokio::test]
async fn partitions_cut_both_directions_and_update_peer_lists() {
    let net = SimNetwork::new(1, SimConfig::RELIABLE);
    let a = net.add_node("a");
    let b = net.add_node("b");
    serve_echo(&a);
    serve_echo(&b);

    net.partition(&"a".into(), &"b".into());
    assert!(matches!(
        a.request(&"b".into(), ECHO, vec![]).await,
        Err(NetworkError::Unreachable(_))
    ));
    assert!(b.ping(&"a".into()).await.is_err());
    assert!(a.peers().borrow().is_empty());

    net.heal_all();
    assert!(a.request(&"b".into(), ECHO, vec![]).await.is_ok());
}

#[tokio::test]
async fn a_peer_without_the_protocol_reports_no_handler() {
    let net = SimNetwork::new(1, SimConfig::RELIABLE);
    let a = net.add_node("a");
    let _b = net.add_node("b");
    assert!(matches!(
        a.request(&"b".into(), ECHO, vec![]).await,
        Err(NetworkError::NoHandler { .. })
    ));
}

#[tokio::test]
async fn a_lost_response_still_reaches_the_peer() {
    let net = SimNetwork::new(
        1,
        SimConfig {
            response_loss: 1.0,
            ..SimConfig::RELIABLE
        },
    );
    let a = net.add_node("a");
    let b = net.add_node("b");
    let mut incoming = b.listen(ECHO);
    let served = tokio::spawn(async move {
        let request = incoming.recv().await.unwrap();
        request.respond(vec![]);
    });

    assert!(matches!(
        a.request(&"b".into(), ECHO, vec![]).await,
        Err(NetworkError::Timeout(_))
    ));
    served.await.unwrap();
}

#[test]
fn the_rng_is_deterministic_and_respects_probabilities() {
    let mut first = SimRng::new(7);
    let mut second = SimRng::new(7);
    let a: Vec<u64> = (0..5).map(|_| first.next_u64()).collect();
    let b: Vec<u64> = (0..5).map(|_| second.next_u64()).collect();
    assert_eq!(a, b);

    let mut rng = SimRng::new(3);
    assert!(!(0..1000).any(|_| rng.chance(0.0)));
    assert!((0..1000).all(|_| rng.chance(1.0)));
    let hits = (0..10_000).filter(|_| rng.chance(0.25)).count();
    assert!((2_000..3_000).contains(&hits), "{hits}");
}
