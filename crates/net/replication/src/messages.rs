//! Wire messages of `tape.replication/2`, in the binary encoding of
//! [`tape_core::ops::wire`].

use std::fmt;

use tape_core::ops::wire::{DecodeError, Decoder, EncodeError, Encoder};
use tape_core::ops::{Clock, OpId, Operation};
use tape_network::Protocol;

/// Protocol identifier. Bump the version on any incompatible message change.
pub const PROTOCOL: Protocol = Protocol("tape.replication/2");

/// Identifies the library being replicated. A device can host several
/// libraries; requests for another library are rejected.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LibraryId(pub String);

impl From<&str> for LibraryId {
    fn from(value: &str) -> Self {
        Self(value.to_owned())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    /// Ask for the peer's clock.
    Hello { library: LibraryId },
    /// Ask for operations the requester is missing, in causal order.
    Pull {
        library: LibraryId,
        known: Clock,
        limit: u32,
    },
    /// Offer operations the peer is missing, in causal order.
    Push {
        library: LibraryId,
        operations: Vec<Operation>,
        /// What the peer held back on the previous pages of this sync
        /// (`Pushed::held`), so that it also holds back what depends on it.
        held: Clock,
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

    pub fn encode(&self) -> Result<Vec<u8>, EncodeError> {
        let mut out = Encoder::default();
        match self {
            Self::Hello { library } => {
                out.u8(0);
                out.text(&library.0)?;
            }
            Self::Pull {
                library,
                known,
                limit,
            } => {
                out.u8(1);
                out.text(&library.0)?;
                out.clock(known)?;
                out.u32(*limit);
            }
            Self::Push {
                library,
                operations,
                held,
            } => {
                out.u8(2);
                out.text(&library.0)?;
                encode_operations(&mut out, operations)?;
                out.clock(held)?;
            }
        }
        Ok(out.finish())
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, DecodeError> {
        let mut input = Decoder::new(bytes);
        let request = match input.u8()? {
            0 => Self::Hello {
                library: LibraryId(input.text()?),
            },
            1 => Self::Pull {
                library: LibraryId(input.text()?),
                known: input.clock()?,
                limit: input.u32()?,
            },
            2 => Self::Push {
                library: LibraryId(input.text()?),
                operations: decode_operations(&mut input)?,
                held: input.clock()?,
            },
            tag => {
                return Err(DecodeError::UnknownTag {
                    what: "request",
                    tag,
                });
            }
        };
        input.finish()?;
        Ok(request)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Response {
    Hello {
        clock: Clock,
    },
    Operations {
        operations: Vec<Operation>,
        /// More operations are missing beyond this page.
        more: bool,
    },
    Pushed {
        /// The peer's clock after applying the pushed operations.
        clock: Clock,
        /// Set when an operation was not causally ready (its dependencies
        /// were missing) or invalid: it and everything after it was skipped.
        stopped_at: Option<OpId>,
        /// Operations held back since the start of this push: dated too far
        /// in the future, or depending on one that is (see
        /// [`crate::Selection::held`]). The latest held back from each device.
        held: Clock,
    },
    Error(RemoteError),
}

impl Response {
    pub fn encode(&self) -> Result<Vec<u8>, EncodeError> {
        let mut out = Encoder::default();
        match self {
            Self::Hello { clock } => {
                out.u8(0);
                out.clock(clock)?;
            }
            Self::Operations { operations, more } => {
                out.u8(1);
                encode_operations(&mut out, operations)?;
                out.bool(*more);
            }
            Self::Pushed {
                clock,
                stopped_at,
                held,
            } => {
                out.u8(2);
                out.clock(clock)?;
                match stopped_at {
                    None => out.u8(0),
                    Some(id) => {
                        out.u8(1);
                        out.op_id(*id);
                    }
                }
                out.clock(held)?;
            }
            Self::Error(error) => {
                out.u8(3);
                match error {
                    RemoteError::WrongLibrary { served } => {
                        out.u8(0);
                        out.text(&served.0)?;
                    }
                    RemoteError::BadRequest(message) => {
                        out.u8(1);
                        out.text(truncate(message))?;
                    }
                    RemoteError::Storage(message) => {
                        out.u8(2);
                        out.text(truncate(message))?;
                    }
                }
            }
        }
        Ok(out.finish())
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, DecodeError> {
        let mut input = Decoder::new(bytes);
        let response = match input.u8()? {
            0 => Self::Hello {
                clock: input.clock()?,
            },
            1 => Self::Operations {
                operations: decode_operations(&mut input)?,
                more: input.bool()?,
            },
            2 => Self::Pushed {
                clock: input.clock()?,
                stopped_at: match input.u8()? {
                    0 => None,
                    1 => Some(input.op_id()?),
                    tag => {
                        return Err(DecodeError::UnknownTag {
                            what: "option",
                            tag,
                        });
                    }
                },
                held: input.clock()?,
            },
            3 => Self::Error(match input.u8()? {
                0 => RemoteError::WrongLibrary {
                    served: LibraryId(input.text()?),
                },
                1 => RemoteError::BadRequest(input.text()?),
                2 => RemoteError::Storage(input.text()?),
                tag => {
                    return Err(DecodeError::UnknownTag {
                        what: "remote error",
                        tag,
                    });
                }
            }),
            tag => {
                return Err(DecodeError::UnknownTag {
                    what: "response",
                    tag,
                });
            }
        };
        input.finish()?;
        Ok(response)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RemoteError {
    WrongLibrary { served: LibraryId },
    BadRequest(String),
    Storage(String),
}

impl fmt::Display for RemoteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::WrongLibrary { served } => {
                write!(f, "peer serves library {} instead", served.0)
            }
            Self::BadRequest(message) => write!(f, "bad request: {message}"),
            Self::Storage(message) => write!(f, "peer storage error: {message}"),
        }
    }
}

fn encode_operations(out: &mut Encoder, operations: &[Operation]) -> Result<(), EncodeError> {
    out.u32(operations.len() as u32);
    for operation in operations {
        out.operation(operation)?;
    }
    Ok(())
}

fn decode_operations(input: &mut Decoder<'_>) -> Result<Vec<Operation>, DecodeError> {
    let count = input.u32()?;
    // Do not trust the count for the allocation: each operation is at least
    // a header long, so a lying peer runs out of input first.
    let mut operations = Vec::new();
    for _ in 0..count {
        operations.push(input.operation()?);
    }
    Ok(operations)
}

/// Error messages are informative only; keep them short enough to encode.
fn truncate(message: &str) -> &str {
    const MAX: usize = 1024;
    if message.len() <= MAX {
        return message;
    }
    let mut end = MAX;
    while !message.is_char_boundary(end) {
        end -= 1;
    }
    &message[..end]
}

#[cfg(test)]
mod tests {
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
}
