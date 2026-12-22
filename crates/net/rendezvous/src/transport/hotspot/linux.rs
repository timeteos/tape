//! Join a phone's temporary access point through NetworkManager. Never persist
//! the network or pass its password as an argument, and don't route internet
//! traffic or DNS through the phone.
use crate::Error;
use std::io::Write;
use std::net::Ipv4Addr;
use std::process::{Command, Stdio};
use std::time::Duration;

fn nm(args: &[&str], secret: Option<&str>) -> Result<String, Error> {
    let mut child = Command::new("nmcli")
        .env("LC_ALL", "C")
        .args(["--wait", "25"])
        .args(args)
        .stdin(if secret.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| Error::Link("Direct Wi-Fi requires NetworkManager and nmcli".into()))?;
    if let Some(password) = secret {
        let _ = writeln!(
            child.stdin.take().unwrap(),
            "802-11-wireless-security.psk:{password}"
        );
    }
    let output = child.wait_with_output().map_err(Error::from)?;
    if !output.status.success() {
        return Err(Error::Link("NetworkManager couldn't connect to the phone. Check that Wi-Fi is enabled and try again.".into()));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

fn active(device: &str) -> String {
    nm(&["-g", "GENERAL.CON-UUID", "device", "show", device], None).unwrap_or_default()
}

pub(crate) struct Connection {
    device: String,
    original: String,
    temporary: String,
}

impl Drop for Connection {
    fn drop(&mut self) {
        let Self {
            device,
            original,
            temporary,
        } = self;
        let (device, original, temporary) = (device.clone(), original.clone(), temporary.clone());
        // Also runs when the future was cancelled while nmcli was activating.
        let _ = std::thread::Builder::new()
            .name("wifi-restore".into())
            .spawn(move || {
                let current = active(&device);
                let _ = nm(&["connection", "delete", "uuid", &temporary], None);
                if (current == temporary || current.is_empty() || current == "--")
                    && uuid::Uuid::parse_str(&original).is_ok()
                {
                    let _ = nm(
                        &["connection", "up", "uuid", &original, "ifname", &device],
                        None,
                    );
                }
            });
    }
}

fn activate(device: String, ssid: &str, passphrase: &str) -> Result<(Connection, Ipv4Addr), Error> {
    let original = active(&device);
    let temporary = uuid::Uuid::new_v4().to_string();
    nm(
        &[
            "connection",
            "add",
            "save",
            "no",
            "type",
            "wifi",
            "ifname",
            &device,
            "con-name",
            "Tape temporary transfer",
            "connection.uuid",
            &temporary,
            "autoconnect",
            "no",
            "ssid",
            ssid,
            "wifi-sec.key-mgmt",
            "wpa-psk",
            "wifi-sec.psk-flags",
            "2",
            "ipv4.method",
            "auto",
            "ipv4.never-default",
            "yes",
            "ipv4.ignore-auto-dns",
            "yes",
            "ipv4.ignore-auto-routes",
            "yes",
            "ipv6.method",
            "disabled",
        ],
        None,
    )?;
    let lease = Connection {
        device,
        original,
        temporary,
    };
    nm(
        &[
            "connection",
            "up",
            "uuid",
            &lease.temporary,
            "ifname",
            &lease.device,
            "passwd-file",
            "/dev/stdin",
        ],
        Some(passphrase),
    )?;
    let options = nm(
        &["-g", "DHCP4.OPTION", "device", "show", &lease.device],
        None,
    )?;
    let gateway = options
        .split('|')
        .filter_map(|s| s.trim().strip_prefix("routers = "))
        .find_map(|s| s.parse::<Ipv4Addr>().ok())
        .filter(Ipv4Addr::is_private)
        .ok_or(Error::NotFound)?;
    Ok((lease, gateway))
}

/// Wait until the access point is on air, and name the Wi-Fi device to join it
/// with. The current connection stays meanwhile.
pub(crate) async fn appears(ssid: String) -> Result<String, Error> {
    let device = blocking(|| {
        let devices = nm(&["-t", "-f", "DEVICE,TYPE,STATE", "device"], None)?;
        devices
            .lines()
            .find_map(|line| {
                let (device, state) = line.split_once(":wifi:")?;
                matches!(state, "connected" | "disconnected").then(|| device.to_owned())
            })
            .ok_or_else(|| Error::Link("Turn on Wi-Fi to connect directly".into()))
    })
    .await?;
    loop {
        let iface = device.clone();
        let networks = blocking(move || {
            nm(
                &[
                    "-g", "SSID", "device", "wifi", "list", "ifname", &iface, "--rescan", "yes",
                ],
                None,
            )
        })
        .await?;
        if networks.lines().any(|name| name == ssid) {
            return Ok(device);
        }
        tokio::time::sleep(Duration::from_secs(3)).await;
    }
}

/// Join it, and give its owner's address.
pub(crate) async fn join(
    device: String,
    ssid: String,
    passphrase: String,
) -> Result<(Connection, Ipv4Addr), Error> {
    blocking(move || activate(device, &ssid, &passphrase)).await
}

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, Error> + Send + 'static,
) -> Result<T, Error> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|e| Error::Protocol(e.to_string()))?
}
