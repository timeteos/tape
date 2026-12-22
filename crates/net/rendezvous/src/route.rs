//! Which networks two devices try, from what they run on. This is the only
//! place that decides it: each transport only knows how to make its own
//! connection.

/// What a device runs on, as far as making connections goes. The number is
/// the one in the invitation's code.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Platform {
    Android = 0,
    /// iPhone and iPad.
    Apple = 1,
    Linux = 2,
    /// macOS and Windows.
    Desktop = 3,
}

impl Platform {
    pub(crate) const ALL: [Self; 4] = [Self::Android, Self::Apple, Self::Linux, Self::Desktop];

    pub fn current() -> Self {
        if cfg!(target_os = "android") {
            Self::Android
        } else if cfg!(target_os = "ios") {
            Self::Apple
        } else if cfg!(target_os = "linux") {
            Self::Linux
        } else {
            Self::Desktop
        }
    }

    /// Whether the system hides the access points nearby from Tape. Such a
    /// device joins one once a signal says it is there.
    pub(crate) fn needs_signal(self) -> bool {
        self == Self::Apple
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Transport {
    /// The network both devices are already on.
    Lan,
    /// The temporary access point of an Android device, which the other joins.
    Hotspot(Host),
    /// Apple's peer-to-peer Wi-Fi (AWDL), or the network the two devices
    /// share: the system picks.
    ApplePeer,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Host {
    Sender,
    Receiver,
}

impl Transport {
    /// Whether it may take a device off its current Wi-Fi.
    pub fn leaves_wifi(self) -> bool {
        matches!(self, Self::Hotspot(_))
    }
}

/// The networks to try, in order. The receiver follows it once it has read
/// the sender's platform in the code. The sender cannot know who will read
/// the code: it gets ready for every receiver ([`offered`]).
pub fn routes(sender: Platform, receiver: Platform) -> &'static [Transport] {
    use Platform::*;
    use Transport::*;
    match (sender, receiver) {
        (Apple, Apple) => &[ApplePeer],
        (Android, Android | Apple | Linux) => &[Lan, Hotspot(Host::Sender)],
        (Apple | Linux, Android) => &[Lan, Hotspot(Host::Receiver)],
        // Neither device can open an access point the other can join.
        (Apple, Linux) | (Linux, Apple | Linux) => &[Lan],
        // Tape cannot change the Wi-Fi network of these yet.
        (Desktop, _) | (_, Desktop) => &[Lan],
    }
}

/// Every transport some receiver may use to reach `sender`.
pub(crate) fn offered(sender: Platform) -> Vec<Transport> {
    let mut all = Vec::new();
    for transport in Platform::ALL.iter().flat_map(|r| routes(sender, *r)) {
        if !all.contains(transport) {
            all.push(*transport);
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_android_devices_open_an_access_point() {
        for sender in Platform::ALL {
            for receiver in Platform::ALL {
                for transport in routes(sender, receiver) {
                    match transport {
                        Transport::Hotspot(Host::Sender) => assert_eq!(sender, Platform::Android),
                        Transport::Hotspot(Host::Receiver) => {
                            assert_eq!(receiver, Platform::Android);
                        }
                        Transport::ApplePeer => {
                            assert_eq!((sender, receiver), (Platform::Apple, Platform::Apple));
                        }
                        Transport::Lan => {}
                    }
                }
            }
        }
    }

    #[test]
    fn a_shared_network_comes_before_leaving_it() {
        for sender in Platform::ALL {
            for receiver in Platform::ALL {
                assert!(!routes(sender, receiver)[0].leaves_wifi());
            }
        }
    }

    #[test]
    fn a_sender_offers_each_transport_once() {
        use Transport::*;
        assert_eq!(offered(Platform::Android), [Lan, Hotspot(Host::Sender)]);
        assert_eq!(
            offered(Platform::Apple),
            [Lan, Hotspot(Host::Receiver), ApplePeer]
        );
        assert_eq!(offered(Platform::Linux), [Lan, Hotspot(Host::Receiver)]);
        assert_eq!(offered(Platform::Desktop), [Lan]);
    }
}
