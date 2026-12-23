//! The invitation: 12 characters, typed or scanned, the same whatever
//! network carries the exchange. They hold 5 fixed bits, the sender's platform
//! (2 bits), the operation (1 bit), 47 random bits and a check digit.
//!
//! Both devices derive from it every name and password they need to find
//! each other, so nothing else has to be exchanged.
use crate::{Error, Operation, Platform};
use tape_network::pairing_code::{checked_data, checked_text};

const RANDOM_BITS: u32 = 47;
/// `Z` comes first: above every private address, so that the code to join a
/// library ([`tape_network::pairing_code::PairingCode`]) never starts with it.
const PREFIX: u64 = 31;

#[derive(Clone, PartialEq, Eq)]
pub struct Code(u64);

/// Never shows the code.
impl std::fmt::Debug for Code {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Code").field(&self.sender()).finish()
    }
}

impl Code {
    pub(crate) fn generate(sender: Platform, operation: Operation) -> Self {
        let head = PREFIX << 3 | (sender as u64) << 1 | u64::from(operation.0);
        Self(head << RANDOM_BITS | rand::random_range(0..1 << RANDOM_BITS))
    }

    /// Case, spaces and hyphens are ignored.
    pub fn parse(text: &str) -> Result<Self, Error> {
        let data = checked_data(text)?;
        if data >> (RANDOM_BITS + 3) != PREFIX {
            return Err(Error::NotAnInvitation);
        }
        Ok(Self(data))
    }

    pub fn operation(&self) -> Operation {
        Operation(self.0 >> RANDOM_BITS & 1 != 0)
    }

    pub fn sender(&self) -> Platform {
        Platform::ALL[(self.0 >> (RANDOM_BITS + 1) & 3) as usize]
    }

    /// The 12 characters, without separators. Both devices authenticate with
    /// them.
    pub fn text(&self) -> String {
        checked_text(self.0)
    }

    /// In three groups of four.
    pub fn display(&self) -> String {
        let text = self.text();
        format!("{}-{}-{}", &text[..4], &text[4..8], &text[8..])
    }

    /// The name the sender announces on a network. Public.
    pub(crate) fn service(&self) -> String {
        self.derive("Tape share service v1", 10)
    }

    /// The name of the temporary access point. Public.
    pub(crate) fn ssid(&self) -> String {
        format!("DIRECT-TA-Tape-{}", self.derive("Tape direct SSID v1", 10))
    }

    /// The WPA2 passphrase of the temporary access point.
    pub(crate) fn passphrase(&self) -> String {
        self.derive("Tape direct WPA2 v1", 32)
    }

    /// What the sender advertises over Bluetooth until it is told that the
    /// access point is open. Public.
    pub(crate) fn signal(&self) -> String {
        let id = self.derive("Tape hotspot signal v1", 32);
        let (a, b, c, d, e) = (&id[..8], &id[8..12], &id[12..16], &id[16..20], &id[20..]);
        format!("{a}-{b}-{c}-{d}-{e}")
    }

    fn derive(&self, context: &str, length: usize) -> String {
        let key = blake3::derive_key(context, self.text().as_bytes());
        blake3::Hash::from(key).to_hex()[..length].to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tape_network::pairing_code::{PairingCode, PairingCodeError};

    #[test]
    fn the_platform_and_the_operation_survive_typing() {
        for sender in Platform::ALL {
            for operation in [Operation(false), Operation(true)] {
                let code = Code::generate(sender, operation);
                assert_eq!(code.text().len(), 12);
                let typed = Code::parse(&code.display().to_lowercase()).unwrap();
                assert_eq!(typed, code);
                assert_eq!(typed.sender(), sender);
                assert_eq!(typed.operation(), operation);
            }
        }
    }

    /// The mobile app reads it there before it connects (`shareCode.ts`).
    #[test]
    fn the_second_character_tells_an_apple_sender() {
        for sender in Platform::ALL {
            for operation in [Operation(false), Operation(true)] {
                for _ in 0..50 {
                    let text = Code::generate(sender, operation).text();
                    let apple = "89ABCDEF".contains(&text[1..2]);
                    assert_eq!(apple, sender == Platform::Apple, "{text}");
                }
            }
        }
    }

    #[test]
    fn typos_and_codes_to_join_a_library_are_refused() {
        let code = Code::generate(Platform::Linux, Operation(true)).text();
        let last = if code.ends_with('0') { "1" } else { "0" };
        assert!(matches!(
            Code::parse(&format!("{}{last}", &code[..11])),
            Err(Error::Code(PairingCodeError::BadChecksum))
        ));
        let join = PairingCode::new([192, 168, 255, 255].into(), 65535, 1, 12).unwrap();
        assert!(matches!(
            Code::parse(&join.to_text()),
            Err(Error::NotAnInvitation)
        ));
        assert!(PairingCode::parse(&code).is_err());
    }

    #[test]
    fn public_names_do_not_show_the_code() {
        let code = Code::generate(Platform::Android, Operation(true));
        assert!(code.ssid().len() <= 32);
        assert_eq!(code.passphrase().len(), 32);
        for public in [
            code.ssid(),
            code.service(),
            code.signal(),
            format!("{code:?}"),
        ] {
            assert!(!public.to_uppercase().contains(&code.text()));
        }
        assert_ne!(code.service(), code.ssid()[15..]);
        assert_eq!(code.signal().len(), 36);
    }
}
