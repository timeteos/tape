mod mdns;
pub(crate) mod pairing;
mod types;

pub(crate) use mdns::MdnsAdvertisement;
pub use mdns::{MdnsDiscovery, MdnsDiscoveryConfig};
pub use pairing::{PairingIdentity, PairingServer};
pub use types::{
    AdvertisedLibrary, DiscoveredPeer, DiscoveredPeerService, Discovery, DiscoveryEvent,
    PairedPeer, PairingCode, PairingSession,
};

pub const TAPE_SERVICE_TYPE: &str = "_tape._tcp.local.";
