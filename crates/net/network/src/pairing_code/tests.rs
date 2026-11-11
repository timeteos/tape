use super::*;
use crate::sim::SimRng;

fn ip(text: &str) -> Ipv4Addr {
    text.parse().unwrap()
}

#[test]
fn range_boundaries_map_to_consecutive_ids() {
    let cases = [
        ("10.0.0.0", 0),
        ("10.255.255.255", 16_777_215),
        ("172.16.0.0", 16_777_216),
        ("172.31.255.255", 17_825_791),
        ("192.168.0.0", 17_825_792),
        ("192.168.255.255", 17_891_327),
    ];
    for (address, id) in cases {
        assert_eq!(encode_address(ip(address)), Ok(id), "{address}");
        assert_eq!(decode_address(id), Ok(ip(address)), "{id}");
    }
    assert_eq!(ADDRESS_COUNT, 17_891_328);
}

#[test]
fn addresses_outside_the_private_ranges_are_rejected() {
    for address in [
        "9.255.255.255",
        "11.0.0.0",
        "172.15.255.255",
        "172.32.0.0",
        "192.167.255.255",
        "192.169.0.0",
        "169.254.1.1",
        "100.64.0.1",
        "8.8.8.8",
        "127.0.0.1",
    ] {
        assert_eq!(
            encode_address(ip(address)),
            Err(PairingCodeError::NotPrivate(ip(address)))
        );
    }
    assert_eq!(
        decode_address(ADDRESS_COUNT),
        Err(PairingCodeError::NoSuchAddress)
    );
}

#[test]
fn random_codes_round_trip_at_every_length() {
    let mut rng = SimRng::new(7);
    for length in MIN_LENGTH..=MAX_LENGTH {
        let bits = token_bits(length).unwrap();
        assert_eq!(bits, 5 * length as u32 - 41);
        for _ in 0..2_000 {
            let address =
                decode_address((rng.next_u64() % u64::from(ADDRESS_COUNT)) as u32).unwrap();
            let token = rng.next_u64() & ((1 << bits) - 1);
            let code =
                PairingCode::new(address, (rng.next_u64() % 65535 + 1) as u16, token, length)
                    .unwrap();
            let text = code.to_text();
            assert_eq!(text.len(), length);
            assert_eq!(PairingCode::parse(&text), Ok(code));
            assert_eq!(PairingCode::parse(&code.to_display()), Ok(code));
        }
    }
}

#[test]
fn codes_have_a_fixed_length_with_leading_zeros() {
    let code = PairingCode::new(ip("10.0.0.0"), 1, 0, 12).unwrap();
    assert_eq!(code.to_text(), "00000000G000");
    assert_eq!(code.to_display(), "0000-0000-G000");
    let code = PairingCode::new(ip("10.0.0.0"), 1, 1, 12).unwrap();
    assert_eq!(code.to_text(), "00000000G001");
    assert_eq!(code.to_display(), "0000-0000-G001");
}

#[test]
fn the_highest_address_and_token_fit() {
    for length in MIN_LENGTH..=MAX_LENGTH {
        let token = (1 << token_bits(length).unwrap()) - 1;
        let code = PairingCode::new(ip("192.168.255.255"), u16::MAX, token, length).unwrap();
        assert_eq!(PairingCode::parse(&code.to_text()), Ok(code));
    }
}

#[test]
fn typing_is_forgiving() {
    let code = PairingCode::new(ip("192.168.1.20"), 49152, 12_345, 12).unwrap();
    let text = code.to_text();
    let lower = text.to_lowercase();
    let spaced = format!(" {}  {} ", &text[..4], &text[4..]);
    for typed in [lower.as_str(), spaced.as_str(), &code.to_display()] {
        assert_eq!(PairingCode::parse(typed), Ok(code), "{typed:?}");
    }
    // Ambiguous letters.
    let zeros = PairingCode::new(ip("10.0.0.0"), 1, 1, 12).unwrap();
    assert_eq!(PairingCode::parse("oOOO-0oOo-GoOi"), Ok(zeros));
    assert_eq!(PairingCode::parse("0000-0000-G00L"), Ok(zeros));
    assert_eq!(PairingCode::parse("0000-0000-G00l"), Ok(zeros));
}

#[test]
fn malformed_codes_are_rejected() {
    assert_eq!(
        PairingCode::parse("0000-000"),
        Err(PairingCodeError::BadLength(7))
    );
    assert_eq!(
        PairingCode::parse("0000-0000-00000"),
        Err(PairingCodeError::BadLength(13))
    );
    assert_eq!(PairingCode::parse(""), Err(PairingCodeError::BadLength(0)));
    assert_eq!(
        PairingCode::parse("0000-0000-G00U"),
        Err(PairingCodeError::BadCharacter('U'))
    );
    assert_eq!(
        PairingCode::parse("0000.0000"),
        Err(PairingCodeError::BadCharacter('.'))
    );
    assert_eq!(
        PairingCode::parse("0000-0000-G00é"),
        Err(PairingCodeError::BadCharacter('é'))
    );
}

#[test]
fn codes_beyond_the_private_ranges_are_rejected() {
    // The first address id past the last range, with any token.
    let bits = token_bits(12).unwrap();
    let payload = u64::from(ADDRESS_COUNT) << (PORT_BITS + bits);
    let text: String = (0..12)
        .rev()
        .map(|i| ALPHABET[((payload >> (5 * i)) & 31) as usize] as char)
        .collect();
    assert_eq!(
        PairingCode::parse(&text),
        Err(PairingCodeError::NoSuchAddress)
    );
    // The largest 12-character code.
    assert_eq!(
        PairingCode::parse("ZZZZ-ZZZZ-ZZZZ"),
        Err(PairingCodeError::NoSuchAddress)
    );
}

#[test]
fn invalid_codes_cannot_be_built() {
    assert_eq!(
        PairingCode::new(ip("8.8.8.8"), 1, 0, 12),
        Err(PairingCodeError::NotPrivate(ip("8.8.8.8")))
    );
    assert_eq!(
        PairingCode::new(ip("10.0.0.1"), 1, 1 << 19, 12),
        Err(PairingCodeError::TokenTooLarge)
    );
    assert_eq!(
        PairingCode::new(ip("10.0.0.1"), 1, 0, 13),
        Err(PairingCodeError::BadLength(13))
    );
}

#[test]
fn zero_ports_and_old_codes_are_rejected() {
    assert_eq!(
        PairingCode::new(ip("10.0.0.1"), 0, 1, DEFAULT_LENGTH),
        Err(PairingCodeError::ZeroPort)
    );
    assert_eq!(
        PairingCode::parse("0000-0000-0001"),
        Err(PairingCodeError::ZeroPort)
    );
    assert_eq!(
        PairingCode::parse("K7Q2-9XMD"),
        Err(PairingCodeError::BadLength(8))
    );
}

#[test]
fn all_nonzero_ports_round_trip_without_changing_the_token() {
    for port in 1..=u16::MAX {
        let code = PairingCode::new(ip("192.168.1.20"), port, 31337, DEFAULT_LENGTH).unwrap();
        let parsed = PairingCode::parse(&code.to_display()).unwrap();
        assert_eq!(parsed, code);
        assert_eq!(parsed.port(), port);
        assert_eq!(parsed.token(), 31337);
    }
}

#[test]
fn debug_output_hides_the_token() {
    let code = PairingCode::new(ip("192.168.1.20"), 65535, 31_337, 12).unwrap();
    let debug = format!("{code:?}");
    assert!(!debug.contains("31337"), "{debug}");
    assert!(!debug.contains(&code.to_text()), "{debug}");
    assert!(debug.contains("192.168.1.20"));
}
