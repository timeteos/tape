//! The pairing code: the inviting device's private IPv4 address,
//! listening port and one-time token, in 12 characters typed on the joining
//! device (ADR 0004).
//!
//! ```text
//! [25 bits: private IPv4 address][16 bits: port][19 bits: token]
//! ```
//!
//! Pure functions only: generating the token (with a secure generator),
//! expiry and attempt limits belong to the pairing session.

use std::fmt;
use std::net::Ipv4Addr;

/// Characters of the code, shown as `XXXX-XXXX-XXXX`.
pub const DEFAULT_LENGTH: usize = 12;
pub const MIN_LENGTH: usize = 12;
pub const MAX_LENGTH: usize = 12;

const ADDRESS_BITS: u32 = 25;
const PORT_BITS: u32 = 16;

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
    /// Codes have 12 characters.
    BadLength(usize),
    /// A character outside Crockford Base32.
    BadCharacter(char),
    /// The token does not fit in the code's token bits.
    TokenTooLarge,
    /// An invitation must name an actual listening port.
    ZeroPort,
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
                "a pairing code has {DEFAULT_LENGTH} characters, not {length}"
            ),
            Self::BadCharacter(c) => write!(f, "'{c}' cannot appear in a pairing code"),
            Self::ZeroPort => f.write_str("a pairing code must contain a nonzero port"),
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

/// Bits of token in a 12-character code: 19.
pub fn token_bits(length: usize) -> Result<u32, PairingCodeError> {
    if !(MIN_LENGTH..=MAX_LENGTH).contains(&length) {
        return Err(PairingCodeError::BadLength(length));
    }
    Ok(5 * length as u32 - ADDRESS_BITS - PORT_BITS)
}

/// An address, listening port and a token. `Debug` hides the token, so that logging a code
/// never reveals it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct PairingCode {
    address: Ipv4Addr,
    port: u16,
    token: u64,
    length: usize,
}

impl PairingCode {
    /// `token` must come from a cryptographically secure generator and fit
    /// in [`token_bits`]`(length)`.
    pub fn new(
        address: Ipv4Addr,
        port: u16,
        token: u64,
        length: usize,
    ) -> Result<Self, PairingCodeError> {
        encode_address(address)?;
        if port == 0 {
            return Err(PairingCodeError::ZeroPort);
        }
        if token >> token_bits(length)? != 0 {
            return Err(PairingCodeError::TokenTooLarge);
        }
        Ok(Self {
            address,
            port,
            token,
            length,
        })
    }

    pub fn address(&self) -> Ipv4Addr {
        self.address
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn token(&self) -> u64 {
        self.token
    }

    pub fn length(&self) -> usize {
        self.length
    }

    /// The code without separator, e.g. `K7Q29XMD3A5B`. Also the password of
    /// the pairing key exchange.
    pub fn to_text(&self) -> String {
        let bits = token_bits(self.length).expect("checked by new");
        let address = encode_address(self.address).expect("checked by new");
        let payload = (u64::from(address) << (PORT_BITS + bits))
            | (u64::from(self.port) << bits)
            | self.token;
        (0..self.length)
            .rev()
            .map(|i| ALPHABET[((payload >> (5 * i)) & 31) as usize] as char)
            .collect()
    }

    /// The code as shown to the user, in three groups: `K7Q2-9XMD-3A5B`.
    pub fn to_display(&self) -> String {
        let text = self.to_text();
        format!("{}-{}-{}", &text[..4], &text[4..8], &text[8..])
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
        let address = u32::try_from(payload >> (PORT_BITS + bits))
            .map_err(|_| PairingCodeError::NoSuchAddress)?;
        let port = ((payload >> bits) & u64::from(u16::MAX)) as u16;
        Self::new(
            decode_address(address)?,
            port,
            payload & ((1 << bits) - 1),
            length,
        )
    }
}

impl fmt::Debug for PairingCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PairingCode")
            .field("address", &self.address)
            .field("port", &self.port)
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
mod tests;
