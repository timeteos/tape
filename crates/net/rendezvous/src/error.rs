use std::fmt;

use tape_network::pairing::PairingError;
use tape_network::pairing_code::PairingCodeError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    Code(PairingCodeError),
    /// A valid code, for something else (joining a library).
    NotAnInvitation,
    /// No network in common, and no way to make one.
    NotFound,
    /// Not connected to any network.
    Offline,
    /// Refused, expired or already used.
    Refused,
    /// This device cannot make this kind of connection.
    Unsupported,
    /// A direct connection failed, with the reason to show.
    Link(String),
    /// The other device broke the exchange.
    Protocol(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Code(error) => error.fmt(f),
            Self::NotAnInvitation => f.write_str("This code is not for sharing music."),
            Self::NotFound => f.write_str(
                "The other device was not found. Check the code, keep Tape open on both devices, \
                 or connect them to the same Wi-Fi.",
            ),
            Self::Offline => f.write_str("Connect this device to a network to share music."),
            Self::Refused => f.write_str("The code has expired or was already used."),
            Self::Unsupported => f.write_str("This device cannot connect directly."),
            Self::Link(reason) => f.write_str(reason),
            Self::Protocol(reason) => write!(f, "The connection failed: {reason}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<PairingCodeError> for Error {
    fn from(error: PairingCodeError) -> Self {
        Self::Code(error)
    }
}

impl From<PairingError> for Error {
    fn from(error: PairingError) -> Self {
        match error {
            PairingError::Code(error) => Self::Code(error),
            PairingError::WrongCode | PairingError::Declined => Self::Refused,
            PairingError::Unreachable(_) | PairingError::NoLocalAddress => Self::NotFound,
            PairingError::Protocol(reason) => Self::Protocol(reason),
        }
    }
}

impl From<std::io::Error> for Error {
    fn from(error: std::io::Error) -> Self {
        Self::Protocol(error.to_string())
    }
}
