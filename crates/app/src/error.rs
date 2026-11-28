use std::error::Error;
use std::fmt;

use tape_network::pairing::PairingError;
use tape_network::pairing_code::{DEFAULT_LENGTH, PairingCodeError};

/// Structured, user-facing presentation of an onboarding or pairing failure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErrorNotice {
    pub title: String,
    pub detail: String,
    /// Whether the failure points to the code typed by the user.
    pub wrong_code: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AppError {
    /// The app left the state this was for: an old session, the wrong mode,
    /// a library or a player that is closing, the app quitting.
    Stale(&'static str),
    /// What the user typed or picked cannot be used; the text says why.
    Invalid(String),
    /// The track's file is not on this device.
    NotOnDevice,
    NotEnoughSpace {
        needed_mb: u64,
        free_mb: u64,
    },
    /// Something this device does not have or has turned off: importing,
    /// syncing, the local network, the storage service.
    Unavailable(&'static str),
    Pairing(PairingError),
    Catalog(String),
    Storage(String),
    /// Anything else: the text says what failed and why.
    Failed(String),
}

pub type AppResult<T> = Result<T, AppError>;

impl AppError {
    /// Format this error for the onboarding / pairing screens so desktop and
    /// mobile show the same title, explanation and wrong-code emphasis.
    pub fn onboarding_notice(&self) -> ErrorNotice {
        match self {
            Self::Pairing(PairingError::Code(PairingCodeError::BadLength(length))) => ErrorNotice {
                title: if *length < DEFAULT_LENGTH {
                    "Incomplete pairing code".to_owned()
                } else {
                    "Wrong pairing code".to_owned()
                },
                detail: format!("A pairing code has {DEFAULT_LENGTH} characters, not {length}."),
                wrong_code: true,
            },
            Self::Pairing(PairingError::Code(PairingCodeError::BadCharacter(c))) => ErrorNotice {
                title: "Wrong pairing code".to_owned(),
                detail: format!(
                    "'{c}' cannot appear in a pairing code. Check the code on the other device and try again."
                ),
                wrong_code: true,
            },
            Self::Pairing(PairingError::Code(
                PairingCodeError::BadChecksum
                | PairingCodeError::NoSuchAddress
                | PairingCodeError::ZeroPort,
            )) => ErrorNotice {
                title: "Wrong pairing code".to_owned(),
                detail: "Check the 12-character code shown on the other device and try again."
                    .to_owned(),
                wrong_code: true,
            },
            Self::Pairing(PairingError::WrongCode) => ErrorNotice {
                title: "Wrong pairing code".to_owned(),
                detail: "This code doesn't match, has expired, or was already used. Check for a typo or generate a new code on the other device."
                    .to_owned(),
                wrong_code: true,
            },
            Self::Pairing(PairingError::Unreachable(address)) => ErrorNotice {
                title: "Couldn't reach the other device".to_owned(),
                detail: format!(
                    "No device answered at {address}. Check the code and make sure both devices are on the same network."
                ),
                wrong_code: false,
            },
            Self::Pairing(PairingError::Declined) => ErrorNotice {
                title: "Pairing declined".to_owned(),
                detail: "The other device declined the pairing request.".to_owned(),
                wrong_code: false,
            },
            Self::Pairing(PairingError::NoLocalAddress) => ErrorNotice {
                title: "No local network".to_owned(),
                detail: "This device has no local network address to share.".to_owned(),
                wrong_code: false,
            },
            Self::Pairing(PairingError::Protocol(message)) => ErrorNotice {
                title: "Pairing failed".to_owned(),
                detail: sentence(message),
                wrong_code: false,
            },
            Self::Pairing(PairingError::Code(other)) => ErrorNotice {
                title: "Wrong pairing code".to_owned(),
                detail: sentence(&other.to_string()),
                wrong_code: true,
            },
            _ => ErrorNotice {
                title: "Something went wrong".to_owned(),
                detail: sentence(&self.to_string()),
                wrong_code: false,
            },
        }
    }
}

fn sentence(text: &str) -> String {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let mut chars = trimmed.chars();
    let mut out = String::with_capacity(trimmed.len() + 1);
    if let Some(first) = chars.next() {
        for upper in first.to_uppercase() {
            out.push(upper);
        }
        out.push_str(chars.as_str());
    }
    if !out.ends_with(['.', '!', '?']) {
        out.push('.');
    }
    out
}

impl fmt::Display for AppError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Stale(text) | Self::Unavailable(text) => formatter.write_str(text),
            Self::Invalid(text) | Self::Storage(text) | Self::Failed(text) => {
                formatter.write_str(text)
            }
            Self::Catalog(text) => write!(formatter, "catalog error: {text}"),
            Self::NotOnDevice => formatter.write_str("this track is not on this device"),
            Self::NotEnoughSpace { needed_mb, free_mb } => write!(
                formatter,
                "Not enough space on this device: {needed_mb} MB to download, {free_mb} MB free"
            ),
            Self::Pairing(error) => write!(formatter, "{error}"),
        }
    }
}

impl Error for AppError {}

impl From<toasty::Error> for AppError {
    fn from(error: toasty::Error) -> Self {
        Self::Failed(format!("database error: {error}"))
    }
}

impl From<tape_catalog::CatalogError> for AppError {
    fn from(error: tape_catalog::CatalogError) -> Self {
        Self::Catalog(error.to_string())
    }
}

impl From<tape_storage::StorageError> for AppError {
    fn from(error: tape_storage::StorageError) -> Self {
        Self::Storage(error.to_string())
    }
}

impl From<PairingError> for AppError {
    fn from(error: PairingError) -> Self {
        Self::Pairing(error)
    }
}

impl From<PairingCodeError> for AppError {
    fn from(error: PairingCodeError) -> Self {
        Self::Pairing(PairingError::Code(error))
    }
}
