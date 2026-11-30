//! AirPlay speakers on the local network, found with mDNS.
use crate::desktop::{OutputSelection, Speaker, SpeakerId};
use mdns_sd::{ServiceDaemon, ServiceEvent};
use std::{
    collections::HashMap,
    net::{IpAddr, Ipv4Addr, SocketAddr},
};
use tokio::sync::watch;

const SERVICE_TYPE: &str = "_raop._tcp.local.";

/// Browses for AirPlay (RAOP) speakers for as long as it lives.
pub struct AirPlaySpeakers {
    daemon: ServiceDaemon,
    found: watch::Receiver<Vec<Speaker>>,
}
impl AirPlaySpeakers {
    /// A selected speaker found again at another address is updated in `outputs`.
    pub fn start(outputs: OutputSelection) -> Result<Self, String> {
        let daemon = ServiceDaemon::new().map_err(|e| e.to_string())?;
        let events = daemon.browse(SERVICE_TYPE).map_err(|e| e.to_string())?;
        let (sender, found) = watch::channel(Vec::new());
        std::thread::Builder::new()
            .name("tape-airplay-discovery".into())
            .spawn(move || {
                let mut speakers = HashMap::<String, Speaker>::new();
                // Ends when the daemon shuts down.
                while let Ok(event) = events.recv() {
                    let changed = match event {
                        ServiceEvent::ServiceResolved(service) => {
                            // The set's order changes between calls; `min` keeps the address
                            // stable, so a new resolution does not move the stream.
                            let ip = service.get_addresses_v4().into_iter().min();
                            let interfaces = interface_addresses();
                            let ip = ip.filter(|ip| !is_this_computer(*ip, &interfaces));
                            let txt = |key: &str| service.get_property_val_str(key);
                            let speaker = ip
                                .map(|ip| SocketAddr::new(ip.into(), service.get_port()))
                                .and_then(|address| {
                                    speaker(
                                        &service.fullname,
                                        [txt("et"), txt("cn"), txt("pw")],
                                        address,
                                    )
                                });
                            update(&mut speakers, service.fullname, speaker)
                        }
                        ServiceEvent::ServiceRemoved(_, fullname) => {
                            update(&mut speakers, fullname, None)
                        }
                        _ => false,
                    };
                    if changed {
                        let mut list: Vec<Speaker> = speakers.values().cloned().collect();
                        list.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.id.cmp(&b.id)));
                        outputs.refresh(&list);
                        sender.send_replace(list);
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Self { daemon, found })
    }
    /// The speakers found so far, sorted by name.
    pub fn list(&self) -> Vec<Speaker> {
        self.found.borrow().clone()
    }
    /// Notifies when the list changes.
    pub fn subscribe(&self) -> watch::Receiver<Vec<Speaker>> {
        self.found.clone()
    }
}
impl Drop for AirPlaySpeakers {
    fn drop(&mut self) {
        let _ = self.daemon.shutdown();
    }
}

/// A Mac (or a host running a receiver) advertises its own receiver; playing
/// there is "this computer". It is one when `ip` is an address of an interface.
fn is_this_computer(ip: Ipv4Addr, interfaces: &[IpAddr]) -> bool {
    interfaces.contains(&IpAddr::V4(ip))
}

/// The addresses of this computer's interfaces now.
fn interface_addresses() -> Vec<IpAddr> {
    let interfaces = if_addrs::get_if_addrs().unwrap_or_default();
    interfaces.iter().map(if_addrs::Interface::ip).collect()
}

/// Sets or removes (`None`) the speaker of a service; says whether the list changed,
/// which includes a speaker found again at another address.
fn update(
    speakers: &mut HashMap<String, Speaker>,
    fullname: String,
    speaker: Option<Speaker>,
) -> bool {
    match speaker {
        Some(speaker) => speakers.insert(fullname, speaker.clone()).as_ref() != Some(&speaker),
        None => speakers.remove(&fullname).is_some(),
    }
}

/// A speaker Tape can play to: no encryption (`et` has 0), uncompressed
/// ALAC (`cn` has 1), no password (`pw` is not `true`).
/// The instance name is `<MAC>@<name>`.
fn speaker(
    fullname: &str,
    [et, cn, pw]: [Option<&str>; 3],
    address: SocketAddr,
) -> Option<Speaker> {
    let has =
        |list: Option<&str>, value: &str| list.is_some_and(|l| l.split(',').any(|v| v == value));
    if !has(et, "0") || !has(cn, "1") || pw == Some("true") {
        return None;
    }
    let instance = fullname.strip_suffix(&format!(".{SERVICE_TYPE}"))?;
    let (id, name) = instance.split_once('@')?;
    Some(Speaker {
        id: SpeakerId(id.into()),
        name: name.into(),
        address,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn address() -> SocketAddr {
        "192.168.1.52:7000".parse().unwrap()
    }

    #[test]
    fn keeps_unencrypted_alac_speakers_without_a_password() {
        let name = "AABBCCDDEEFF@Malle Bleue._raop._tcp.local.";
        let found = speaker(name, [Some("0,3,5"), Some("0,1,2,3"), None], address()).unwrap();
        assert_eq!(found.id, SpeakerId("AABBCCDDEEFF".into()));
        assert_eq!(found.name, "Malle Bleue");
        assert_eq!(found.address, address());
        assert!(speaker(name, [Some("0,4"), Some("0,1"), Some("false")], address()).is_some());
        assert!(speaker(name, [Some("3,5"), Some("0,1"), None], address()).is_none());
        assert!(speaker(name, [Some("0"), Some("0,2"), None], address()).is_none());
        assert!(speaker(name, [Some("0"), Some("1"), Some("true")], address()).is_none());
        assert!(speaker(name, [None, None, None], address()).is_none());
    }

    #[test]
    fn the_list_changes_with_a_new_speaker_a_new_address_or_a_removal() {
        let found = speaker(
            "AA@Salon._raop._tcp.local.",
            [Some("0"), Some("1"), None],
            address(),
        );
        let name = || "AA@Salon._raop._tcp.local.".to_owned();
        let mut speakers = HashMap::new();
        assert!(update(&mut speakers, name(), found.clone()));
        assert!(!update(&mut speakers, name(), found.clone()));
        let mut moved = found.unwrap();
        moved.address = "192.168.1.53:7000".parse().unwrap();
        assert!(update(&mut speakers, name(), Some(moved)));
        assert!(update(&mut speakers, name(), None));
        assert!(!update(&mut speakers, name(), None));
    }

    #[test]
    fn this_computer_is_not_a_speaker() {
        let interfaces = [
            IpAddr::V4(Ipv4Addr::LOCALHOST),
            IpAddr::V4(Ipv4Addr::new(192, 168, 1, 10)),
            "fe80::1".parse().unwrap(),
        ];
        assert!(is_this_computer(
            Ipv4Addr::new(192, 168, 1, 10),
            &interfaces
        ));
        assert!(!is_this_computer(
            Ipv4Addr::new(192, 168, 1, 52),
            &interfaces
        ));
    }

    #[test]
    fn the_name_may_contain_dots_and_must_have_a_mac() {
        let txt = [Some("0"), Some("1"), None];
        let found = speaker("AA@Salle 2.1._raop._tcp.local.", txt, address()).unwrap();
        assert_eq!(found.name, "Salle 2.1");
        assert!(speaker("Salon._raop._tcp.local.", txt, address()).is_none());
    }
}
