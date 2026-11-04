//! The pairing code: the inviting device's private IPv4 address and a
//! one-time token, in 8 to 12 characters the user types on the joining
//! device (ADR 0004).
//!
//! ```text
//! [25 bits: private IPv4 address][5 × length − 25 bits: token]
//! ```
//!
//! Pure functions only: generating the token (with a secure generator),
//! expiry and attempt limits belong to the pairing session.

use std::fmt;
use std::net::Ipv4Addr;

/// Characters of the default code, shown as `XXXX-XXXX`.
pub const DEFAULT_LENGTH: usize = 8;
pub const MIN_LENGTH: usize = 8;
pub const MAX_LENGTH: usize = 12;

const ADDRESS_BITS: u32 = 25;

/// Crockford Base32: no `I`, `L`, `O`, `U`.
const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// The private ranges of RFC 1918, laid end to end: (first address, size).
const RANGES: [(Ipv4Addr, u32); 3] = [
    (Ipv4Addr::new(10, 0, 0, 0), 1 << 24),
    (Ipv4Addr::new(172, 16, 0, 0), 1 << 20),
    (Ipv4Addr::new(192, 168, 0, 0), 1 << 16),
];

/// Number of encodable addresses: 17,891,328.
pub const ADDRESS_COUNT: u32 = (1 << 24) + (1 << 20) + (1 << 16);
const _: () = assert!(ADDRESS_COUNT <= 1 << ADDRESS_BITS);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PairingCodeError {
    /// Not in `10.0.0.0/8`, `172.16.0.0/12` or `192.168.0.0/16`.
    NotPrivate(Ipv4Addr),
    /// Codes have 8 to 12 characters.
    BadLength(usize),
    /// A character outside Crockford Base32.
    BadCharacter(char),
    /// The token does not fit in the code's token bits.
    TokenTooLarge,
    /// The code decodes to no private address (a typo).
    NoSuchAddress,
}

impl fmt::Display for PairingCodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotPrivate(address) => {
                write!(f, "{address} is not a private address of the local network")
            }
            Self::BadLength(length) => write!(
                f,
                "a pairing code has {MIN_LENGTH} to {MAX_LENGTH} characters, not {length}"
            ),
            Self::BadCharacter(c) => write!(f, "'{c}' cannot appear in a pairing code"),
            Self::TokenTooLarge => f.write_str("the token does not fit in the code"),
            Self::NoSuchAddress => f.write_str("this code is not valid (check for a typo)"),
        }
    }
}

impl std::error::Error for PairingCodeError {}

/// The address's position in the private ranges laid end to end.
pub fn encode_address(address: Ipv4Addr) -> Result<u32, PairingCodeError> {
    let mut offset = 0;
    for (first, size) in RANGES {
        let position = u32::from(address).wrapping_sub(u32::from(first));
        if position < size {
            return Ok(offset + position);
        }
        offset += size;
    }
    Err(PairingCodeError::NotPrivate(address))
}

/// The inverse of [`encode_address`].
pub fn decode_address(mut id: u32) -> Result<Ipv4Addr, PairingCodeError> {
    for (first, size) in RANGES {
        if id < size {
            return Ok(Ipv4Addr::from(u32::from(first) + id));
        }
        id -= size;
    }
    Err(PairingCodeError::NoSuchAddress)
}

/// Bits of token in a code of `length` characters: 15 for 8, 35 for 12.
pub fn token_bits(length: usize) -> Result<u32, PairingCodeError> {
    if !(MIN_LENGTH..=MAX_LENGTH).contains(&length) {
        return Err(PairingCodeError::BadLength(length));
    }
    Ok(5 * length as u32 - ADDRESS_BITS)
}

/// An address and a token. `Debug` hides the token, so that logging a code
/// never reveals it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct PairingCode {
    address: Ipv4Addr,
    token: u64,
    length: usize,
}

impl PairingCode {
    /// `token` must come from a cryptographically secure generator and fit
    /// in [`token_bits`]`(length)`.
    pub fn new(address: Ipv4Addr, token: u64, length: usize) -> Result<Self, PairingCodeError> {
        encode_address(address)?;
        if token >> token_bits(length)? != 0 {
            return Err(PairingCodeError::TokenTooLarge);
        }
        Ok(Self {
            address,
            token,
            length,
        })
    }

    pub fn address(&self) -> Ipv4Addr {
        self.address
    }

    pub fn token(&self) -> u64 {
        self.token
    }

    pub fn length(&self) -> usize {
        self.length
    }

    /// The code without separator, e.g. `K7Q29XMD`. Also the password of
    /// the pairing key exchange.
    pub fn to_text(&self) -> String {
        let bits = token_bits(self.length).expect("checked by new");
        let address = encode_address(self.address).expect("checked by new");
        let payload = (u64::from(address) << bits) | self.token;
        (0..self.length)
            .rev()
            .map(|i| ALPHABET[((payload >> (5 * i)) & 31) as usize] as char)
            .collect()
    }

    /// The code as shown to the user, in two groups: `K7Q2-9XMD`.
    pub fn to_display(&self) -> String {
        let text = self.to_text();
        let (first, second) = text.split_at(text.len().div_ceil(2));
        format!("{first}-{second}")
    }

    /// Read a code typed by the user: case-insensitive, separators (`-`,
    /// spaces) ignored, `O` read as `0`, `I` and `L` as `1`.
    pub fn parse(text: &str) -> Result<Self, PairingCodeError> {
        let mut payload: u64 = 0;
        let mut length = 0;
        for c in text.chars() {
            if c == '-' || c.is_whitespace() {
                continue;
            }
            let value = digit(c).ok_or(PairingCodeError::BadCharacter(c))?;
            length += 1;
            if length > MAX_LENGTH {
                return Err(PairingCodeError::BadLength(length));
            }
            payload = (payload << 5) | u64::from(value);
        }
        let bits = token_bits(length)?;
        let address =
            u32::try_from(payload >> bits).map_err(|_| PairingCodeError::NoSuchAddress)?;
        Ok(Self {
            address: decode_address(address)?,
            token: payload & ((1 << bits) - 1),
            length,
        })
    }
}

impl fmt::Debug for PairingCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PairingCode")
            .field("address", &self.address)
            .field("token", &"<hidden>")
            .field("length", &self.length)
            .finish()
    }
}

fn digit(c: char) -> Option<u8> {
    let c = match c.to_ascii_uppercase() {
        'O' => '0',
        'I' | 'L' => '1',
        c => c,
    };
    ALPHABET
        .iter()
        .position(|&a| a as char == c)
        .map(|i| i as u8)
}

#[cfg(test)]
mod tests {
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
            assert_eq!(bits, 5 * length as u32 - 25);
            for _ in 0..2_000 {
                let address =
                    decode_address((rng.next_u64() % u64::from(ADDRESS_COUNT)) as u32).unwrap();
                let token = rng.next_u64() & ((1 << bits) - 1);
                let code = PairingCode::new(address, token, length).unwrap();
                let text = code.to_text();
                assert_eq!(text.len(), length);
                assert_eq!(PairingCode::parse(&text), Ok(code));
                assert_eq!(PairingCode::parse(&code.to_display()), Ok(code));
            }
        }
    }

    #[test]
    fn codes_have_a_fixed_length_with_leading_zeros() {
        let code = PairingCode::new(ip("10.0.0.0"), 0, 8).unwrap();
        assert_eq!(code.to_text(), "00000000");
        assert_eq!(code.to_display(), "0000-0000");
        let code = PairingCode::new(ip("10.0.0.0"), 1, 9).unwrap();
        assert_eq!(code.to_text(), "000000001");
        assert_eq!(code.to_display(), "00000-0001");
    }

    #[test]
    fn the_highest_address_and_token_fit() {
        for length in MIN_LENGTH..=MAX_LENGTH {
            let token = (1 << token_bits(length).unwrap()) - 1;
            let code = PairingCode::new(ip("192.168.255.255"), token, length).unwrap();
            assert_eq!(PairingCode::parse(&code.to_text()), Ok(code));
        }
    }

    #[test]
    fn typing_is_forgiving() {
        let code = PairingCode::new(ip("192.168.1.20"), 12_345, 8).unwrap();
        let text = code.to_text();
        let lower = text.to_lowercase();
        let spaced = format!(" {}  {} ", &text[..4], &text[4..]);
        for typed in [lower.as_str(), spaced.as_str(), &code.to_display()] {
            assert_eq!(PairingCode::parse(typed), Ok(code), "{typed:?}");
        }
        // Ambiguous letters.
        let zeros = PairingCode::new(ip("10.0.0.0"), 1, 8).unwrap();
        assert_eq!(PairingCode::parse("oOOO-0oOi"), Ok(zeros));
        assert_eq!(PairingCode::parse("0000-000L"), Ok(zeros));
        assert_eq!(PairingCode::parse("0000-000l"), Ok(zeros));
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
            PairingCode::parse("0000-000U"),
            Err(PairingCodeError::BadCharacter('U'))
        );
        assert_eq!(
            PairingCode::parse("0000.0000"),
            Err(PairingCodeError::BadCharacter('.'))
        );
        assert_eq!(
            PairingCode::parse("0000-000é"),
            Err(PairingCodeError::BadCharacter('é'))
        );
    }

    #[test]
    fn codes_beyond_the_private_ranges_are_rejected() {
        // The first address id past the last range, with any token.
        let bits = token_bits(8).unwrap();
        let payload = u64::from(ADDRESS_COUNT) << bits;
        let text: String = (0..8)
            .rev()
            .map(|i| ALPHABET[((payload >> (5 * i)) & 31) as usize] as char)
            .collect();
        assert_eq!(
            PairingCode::parse(&text),
            Err(PairingCodeError::NoSuchAddress)
        );
        // The largest 8-character code.
        assert_eq!(
            PairingCode::parse("ZZZZ-ZZZZ"),
            Err(PairingCodeError::NoSuchAddress)
        );
    }

    #[test]
    fn invalid_codes_cannot_be_built() {
        assert_eq!(
            PairingCode::new(ip("8.8.8.8"), 0, 8),
            Err(PairingCodeError::NotPrivate(ip("8.8.8.8")))
        );
        assert_eq!(
            PairingCode::new(ip("10.0.0.1"), 1 << 15, 8),
            Err(PairingCodeError::TokenTooLarge)
        );
        assert_eq!(
            PairingCode::new(ip("10.0.0.1"), 0, 13),
            Err(PairingCodeError::BadLength(13))
        );
    }

    #[test]
    fn debug_output_hides_the_token() {
        let code = PairingCode::new(ip("192.168.1.20"), 31_337, 8).unwrap();
        let debug = format!("{code:?}");
        assert!(!debug.contains("31337"), "{debug}");
        assert!(!debug.contains(&code.to_text()), "{debug}");
        assert!(debug.contains("192.168.1.20"));
    }
}
