use super::*;

#[test]
fn messages_round_trip_and_reject_what_does_not_fit() {
    let request = Request {
        library: "lib".into(),
        blobs: vec![BlobId([1; 32]), BlobId([2; 32])],
    };
    assert_eq!(Request::decode(&request.encode().unwrap()), Ok(request));
    let granted = Response::Granted {
        token: "abc".into(),
        files: vec![
            (BlobId([1; 32]), Some("flac".into())),
            (BlobId([2; 32]), None),
        ],
    };
    assert_eq!(Response::decode(&granted.encode().unwrap()), Ok(granted));
    for response in [Response::WrongLibrary, Response::BadRequest("no".into())] {
        assert_eq!(Response::decode(&response.encode().unwrap()), Ok(response));
    }
    // An unsafe extension is dropped.
    let unsafe_extension = Response::Granted {
        token: "abc".into(),
        files: vec![(BlobId([1; 32]), Some("../x".into()))],
    };
    assert_eq!(
        Response::decode(&unsafe_extension.encode().unwrap()),
        Ok(Response::Granted {
            token: "abc".into(),
            files: vec![(BlobId([1; 32]), None)],
        })
    );
    // Too many files, trailing bytes, a short blob id.
    let too_many = Request {
        library: "lib".into(),
        blobs: vec![BlobId([0; 32]); MAX_BLOBS + 1],
    };
    assert!(Request::decode(&too_many.encode().unwrap()).is_err());
    let mut trailing = Response::WrongLibrary.encode().unwrap();
    trailing.push(0);
    assert!(Response::decode(&trailing).is_err());
    let mut short = Encoder::default();
    short.text("lib").unwrap();
    short.u32(1);
    short.bytes(&[1; 31]);
    assert!(Request::decode(&short.finish()).is_err());
}

#[test]
fn malformed_answers_are_refused() {
    let granted = Response::Granted {
        token: "abc".into(),
        files: vec![(BlobId([1; 32]), Some("flac".into()))],
    }
    .encode()
    .unwrap();
    // Every truncation of a valid answer.
    for end in 0..granted.len() {
        assert!(Response::decode(&granted[..end]).is_err(), "{end}");
    }
    // An unknown kind of answer.
    assert!(Response::decode(&[9]).is_err());
    // More files than a ticket covers.
    let mut many = Encoder::default();
    many.u8(0);
    many.text("abc").unwrap();
    many.u32(MAX_BLOBS as u32 + 1);
    assert!(Response::decode(&many.finish()).is_err());
}

#[test]
fn tokens_are_long_and_fresh() {
    let token = new_token();
    assert_eq!(token.len(), 64);
    assert!(token.bytes().all(|byte| byte.is_ascii_hexdigit()));
    assert_ne!(token, new_token());
}
