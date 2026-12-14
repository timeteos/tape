use std::fmt;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// A device's membership of one library: the id its operations carry
/// there. Drawn at random each time a device becomes a member (it creates
/// the library, or is paired into it), and recorded with its key by
/// `AddDevice`; a device paired again gets a new one, so it never reuses an
/// operation id (ADR 0001, "Device id"). Not derived from the key,
/// which is the device on the network, the same in all its libraries. With
/// a handful of devices per library two equal ids are practically
/// impossible.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DeviceId(pub u64);

impl fmt::Display for DeviceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:016x}", self.0)
    }
}

/// A device's public key: P-256, SEC1 compressed (a `0x02` or `0x03` byte,
/// then the 32-byte x coordinate). Proves who a peer is on the network
/// (ADR 0004), in every library the device belongs to.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DeviceKey(pub [u8; 33]);

impl DeviceKey {
    /// Has the prefix of a compressed point. Whether it is on the curve is
    /// checked by the network when the key is used.
    pub fn is_well_formed(&self) -> bool {
        matches!(self.0[0], 0x02 | 0x03)
    }
}

impl fmt::Display for DeviceKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for byte in self.0 {
            write!(f, "{byte:02x}")?;
        }
        Ok(())
    }
}

impl fmt::Debug for DeviceKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "DeviceKey({self})")
    }
}

/// A library's discovery secret (ADR 0004): 32 random bytes shared by its
/// members, so that they recognize each other's announcements on a local
/// network without telling anyone else who they are. It also grants sync
/// access, subject to signed device identity and local removal checks.
/// Never log it; protect it like a device private key.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct DiscoverySecret(pub [u8; 32]);

impl fmt::Debug for DiscoverySecret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("DiscoverySecret(..)")
    }
}

/// "The laptop's 42nd operation". Sequences start at 1 and have no gaps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct OpId {
    pub device: DeviceId,
    pub sequence: u32,
}

impl OpId {
    pub fn new(device: DeviceId, sequence: u32) -> Self {
        Self { device, sequence }
    }
}

impl fmt::Display for OpId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.device, self.sequence)
    }
}

/// A track is identified by the operation that registered it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TrackId(pub OpId);

/// A tag is identified by the operation that created it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TagId(pub OpId);

/// A file's content: its blake3 hash.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BlobId(pub [u8; 32]);

impl fmt::Display for BlobId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for byte in self.0 {
            write!(f, "{byte:02x}")?;
        }
        Ok(())
    }
}

impl fmt::Debug for BlobId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "BlobId({self})")
    }
}

// Conversions to and from the string ids at the crate root, which views and
// the UI use as opaque keys. A track created by operation `laptop/42` is
// `"<laptop as 16 hex digits>-42"`.

/// A string that is not the text form of an id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseIdError(pub String);

impl fmt::Display for ParseIdError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "not a valid id: {:?}", self.0)
    }
}

impl std::error::Error for ParseIdError {}

impl OpId {
    /// `"<device as 16 hex digits>-<sequence>"`.
    pub fn to_text(self) -> String {
        format!("{}-{}", self.device, self.sequence)
    }

    pub fn parse_text(text: &str) -> Result<Self, ParseIdError> {
        let error = || ParseIdError(text.to_owned());
        let (device, sequence) = text.split_once('-').ok_or_else(error)?;
        if device.len() != 16 {
            return Err(error());
        }
        let device = u64::from_str_radix(device, 16).map_err(|_| error())?;
        let sequence = sequence.parse::<u32>().map_err(|_| error())?;
        Ok(OpId::new(DeviceId(device), sequence))
    }
}

impl From<TrackId> for crate::TrackId {
    fn from(id: TrackId) -> Self {
        crate::TrackId(id.0.to_text())
    }
}

impl TryFrom<&crate::TrackId> for TrackId {
    type Error = ParseIdError;

    fn try_from(id: &crate::TrackId) -> Result<Self, Self::Error> {
        OpId::parse_text(&id.0).map(TrackId)
    }
}

impl From<TagId> for crate::TagId {
    fn from(id: TagId) -> Self {
        crate::TagId(id.0.to_text())
    }
}

impl TryFrom<&crate::TagId> for TagId {
    type Error = ParseIdError;

    fn try_from(id: &crate::TagId) -> Result<Self, Self::Error> {
        OpId::parse_text(&id.0).map(TagId)
    }
}

impl BlobId {
    const PREFIX: &'static str = "blake3:";

    /// Whether the file at `path` is this blob: `size` bytes that hash to
    /// it. Reads the whole file; call it on a blocking thread.
    pub fn is_content_of(&self, path: &std::path::Path, size: u64) -> bool {
        let Ok(metadata) = std::fs::metadata(path) else {
            return false;
        };
        if !metadata.is_file() || metadata.len() != size {
            return false;
        }
        let Ok(mut file) = std::fs::File::open(path) else {
            return false;
        };
        let mut hasher = blake3::Hasher::new();
        hasher.update_reader(&mut file).is_ok() && *hasher.finalize().as_bytes() == self.0
    }

    /// `"blake3:<64 hex digits>"`.
    pub fn to_text(self) -> String {
        format!("{}{self}", Self::PREFIX)
    }

    pub fn parse_text(text: &str) -> Result<Self, ParseIdError> {
        let error = || ParseIdError(text.to_owned());
        let hex = text.strip_prefix(Self::PREFIX).ok_or_else(error)?;
        if hex.len() != 64 || !hex.is_ascii() {
            return Err(error());
        }
        let mut bytes = [0u8; 32];
        for (i, byte) in bytes.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).map_err(|_| error())?;
        }
        Ok(BlobId(bytes))
    }
}

impl Serialize for BlobId {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_text())
    }
}

impl<'de> Deserialize<'de> for BlobId {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        BlobId::parse_text(&text).map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_round_trip_through_their_text_form() {
        let track = TrackId(OpId::new(DeviceId(0xab), 42));
        let text = crate::TrackId::from(track);
        assert_eq!(text.0, "00000000000000ab-42");
        assert_eq!(TrackId::try_from(&text), Ok(track));

        let blob = BlobId([0x5a; 32]);
        let text = blob.to_text();
        assert!(text.starts_with("blake3:5a5a"));
        assert_eq!(BlobId::parse_text(&text), Ok(blob));

        for bad in [
            "",
            "ab-1",
            "00000000000000ab",
            "00000000000000ab-x",
            "zz00000000000000-1",
        ] {
            assert!(OpId::parse_text(bad).is_err(), "{bad}");
        }
        assert!(BlobId::parse_text("blake3:00").is_err());
    }
}

#[cfg(test)]
mod device_key_tests {
    use super::*;

    #[test]
    fn a_key_is_well_formed_with_the_prefix_of_a_compressed_point() {
        assert!(DeviceKey([2; 33]).is_well_formed());
        assert!(DeviceKey([3; 33]).is_well_formed());
        assert!(!DeviceKey([4; 33]).is_well_formed());
    }
}
