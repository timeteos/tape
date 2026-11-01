//! Wire messages of `tape.replication/1`.

use serde::{Deserialize, Serialize};
use tape_core::legacy::{OpId, Operation, VersionVector};
use tape_network::Protocol;

/// Protocol identifier. Bump the version on any incompatible message change.
pub const PROTOCOL: Protocol = Protocol("tape.replication/1");

/// Identifies the library being replicated. A device can host several
/// libraries; requests for another library are rejected.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct LibraryId(pub String);

impl From<&str> for LibraryId {
    fn from(value: &str) -> Self {
        Self(value.to_owned())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Request {
    /// Ask for the peer's clock.
    Hello { library: LibraryId },
    /// Ask for operations the requester is missing, in causal order.
    Pull {
        library: LibraryId,
        known: VersionVector,
        limit: u32,
    },
    /// Offer operations the peer is missing, in causal order.
    Push {
        library: LibraryId,
        operations: Vec<Operation>,
    },
}

impl Request {
    pub fn library(&self) -> &LibraryId {
        match self {
            Self::Hello { library } | Self::Pull { library, .. } | Self::Push { library, .. } => {
                library
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Response {
    Hello {
        clock: VersionVector,
    },
    Operations {
        operations: Vec<Operation>,
        /// More operations are missing beyond this page.
        more: bool,
    },
    Pushed {
        /// The peer's clock after applying the pushed operations.
        clock: VersionVector,
        /// Set when an operation was not causally ready (its dependencies
        /// were missing) or invalid: it and everything after it was skipped.
        stopped_at: Option<OpId>,
    },
    Error(RemoteError),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum RemoteError {
    WrongLibrary { served: LibraryId },
    BadRequest(String),
    Storage(String),
}

impl std::fmt::Display for RemoteError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::WrongLibrary { served } => {
                write!(f, "peer serves library {} instead", served.0)
            }
            Self::BadRequest(message) => write!(f, "bad request: {message}"),
            Self::Storage(message) => write!(f, "peer storage error: {message}"),
        }
    }
}

pub(crate) fn encode<T: Serialize>(message: &T) -> Vec<u8> {
    serde_json::to_vec(message).expect("replication messages always serialize")
}

pub(crate) fn decode<'a, T: Deserialize<'a>>(bytes: &'a [u8]) -> Result<T, String> {
    serde_json::from_slice(bytes).map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tape_core::legacy::{OperationKind, Tag};

    #[test]
    fn messages_round_trip() {
        let mut basis = VersionVector::default();
        basis.observe(&OpId::new("a", 1));
        let request = Request::Push {
            library: "lib".into(),
            operations: vec![Operation {
                id: OpId::new("a", 2),
                basis,
                kind: OperationKind::RegisterTag {
                    tag: Tag {
                        id: "t".into(),
                        name: "jazz".into(),
                    },
                },
            }],
        };
        assert_eq!(decode::<Request>(&encode(&request)).unwrap(), request);
        assert!(decode::<Request>(b"not json").is_err());
    }
}
