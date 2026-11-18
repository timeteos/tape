use std::error::Error;
use std::fmt;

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
    Pairing(tape_network::pairing::PairingError),
    Catalog(String),
    Storage(String),
    /// Anything else: the text says what failed and why.
    Failed(String),
}

pub type AppResult<T> = Result<T, AppError>;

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

impl From<tape_network::pairing::PairingError> for AppError {
    fn from(error: tape_network::pairing::PairingError) -> Self {
        Self::Pairing(error)
    }
}

impl From<tape_network::pairing_code::PairingCodeError> for AppError {
    fn from(error: tape_network::pairing_code::PairingCodeError) -> Self {
        Self::Invalid(error.to_string())
    }
}
