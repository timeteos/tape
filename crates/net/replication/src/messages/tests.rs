use super::*;
use tape_core::ops::{DeviceId, OperationKind, Timestamp};

#[test]
fn messages_round_trip() {
    let device = DeviceId(7);
    let clock: Clock = [(device, 1)].into_iter().collect();
    let operation = Operation {
        id: OpId::new(device, 2),
        timestamp: Timestamp(5),
        kind: OperationKind::RegisterTag {
            name: "jazz".into(),
            image: tape_core::ops::Cover {
                blob: tape_core::BlobId([5; 32]),
                size: 77,
            },
        },
    };
    let requests = [
        Request::Hello {
            library: "lib".into(),
        },
        Request::Pull {
            library: "lib".into(),
            known: clock.clone(),
            limit: 10,
        },
        Request::Push {
            library: "lib".into(),
            operations: vec![operation.clone()],
            held: clock.clone(),
        },
    ];
    for request in requests {
        assert_eq!(
            Request::decode(&request.encode().unwrap()).unwrap(),
            request
        );
    }
    let responses = [
        Response::Hello {
            clock: clock.clone(),
        },
        Response::Operations {
            operations: vec![operation],
            more: true,
        },
        Response::Pushed {
            clock: clock.clone(),
            stopped_at: Some(OpId::new(device, 3)),
            held: clock,
        },
        Response::Error(RemoteError::WrongLibrary {
            served: "other".into(),
        }),
        Response::Error(RemoteError::Storage("x".repeat(100_000))),
    ];
    for response in responses {
        let decoded = Response::decode(&response.encode().unwrap()).unwrap();
        match (&decoded, &response) {
            (
                Response::Error(RemoteError::Storage(short)),
                Response::Error(RemoteError::Storage(long)),
            ) => assert!(long.starts_with(short.as_str()) && short.len() == 1024),
            _ => assert_eq!(decoded, response),
        }
    }
    assert!(Request::decode(b"not a request").is_err());
}
