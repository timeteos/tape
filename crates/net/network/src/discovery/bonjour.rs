//! The transport on iOS: the system's Bonjour daemon (mDNSResponder),
//! through the `dns_sd` C API of libSystem, which an iOS app may use without
//! the multicast entitlement. The mechanisms (records, queries, reconnecting)
//! are in ADR 0004, section 6.
//!
//! One thread owns the single daemon connection that every operation shares,
//! and is the only one to call `dns_sd`. Callbacks run on it, inside
//! `DNSServiceProcessResult`.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::ffi::{CStr, CString, c_char, c_void};
use std::io::{ErrorKind, Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::ptr;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use super::{DiscoveryError, MAX_SEEN, Shared, Transport, lock};

/// How often this device's addresses are compared, and a lost daemon
/// connection retried. mdns-sd checks addresses as often.
const TICK: Duration = Duration::from_secs(5);
/// Time to live of the host's address records, the usual one for hosts.
const HOST_TTL: u32 = 120;

pub(super) struct Bonjour {
    commands: Sender<Command>,
    /// Wakes the thread up to read `commands`.
    wake: UnixStream,
    thread: Mutex<Option<JoinHandle<()>>>,
}

enum Command {
    Announce {
        name: CString,
        host: CString,
        port: u16,
    },
    Withdraw,
    Stop,
}

impl Bonjour {
    /// Browse `service_type` (`_name._tcp.local.`) on a thread of its own,
    /// which feeds `shared` and `moved` until [`Transport::shutdown`].
    pub(super) fn start(
        service_type: &str,
        shared: Arc<Shared>,
        moved: Sender<()>,
    ) -> Result<Self, DiscoveryError> {
        let (regtype, domain) = service_type
            .strip_suffix("local.")
            .and_then(|regtype| regtype.strip_suffix('.'))
            .and_then(|regtype| CString::new(regtype).ok())
            .map(|regtype| (regtype, c"local.".to_owned()))
            .ok_or_else(|| DiscoveryError(format!("not a local service type: {service_type}")))?;
        let (wake, woken) = UnixStream::pair()?;
        wake.set_nonblocking(true)?;
        woken.set_nonblocking(true)?;
        let (commands, received) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("tape-discovery".to_owned())
            .spawn(move || {
                let looper = Looper {
                    regtype,
                    domain,
                    shared,
                    moved,
                    state: RefCell::new(State::new()),
                };
                looper.run(&woken, &received);
            })?;
        Ok(Self {
            commands,
            wake,
            thread: Mutex::new(Some(thread)),
        })
    }

    fn send(&self, command: Command) {
        if self.commands.send(command).is_ok() {
            // A full socket already holds a wake-up.
            let _ = (&self.wake).write(&[0]);
        }
    }
}

impl Transport for Bonjour {
    fn announce(&self, name: &str, host: &str, port: u16) -> Result<(), DiscoveryError> {
        let name = CString::new(name).map_err(|error| DiscoveryError(error.to_string()))?;
        let host = CString::new(host).map_err(|error| DiscoveryError(error.to_string()))?;
        self.send(Command::Announce { name, host, port });
        Ok(())
    }

    fn withdraw(&self) {
        self.send(Command::Withdraw);
    }

    fn shutdown(&self) {
        self.send(Command::Stop);
        if let Some(thread) = lock(&self.thread).take()
            && thread.thread().id() != std::thread::current().id()
        {
            let _ = thread.join();
        }
    }
}

/// The thread's side. Lives as long as the thread; operations point to it
/// (browsing) or to a [`Target`] it owns.
struct Looper {
    regtype: CString,
    domain: CString,
    shared: Arc<Shared>,
    moved: Sender<()>,
    /// Borrowed briefly, never across a call into `dns_sd` that can run a
    /// callback (`DNSServiceProcessResult`) or into [`Shared`].
    state: RefCell<State>,
}

struct State {
    /// The connection every operation shares; null while disconnected.
    /// Deallocating it ends every operation.
    connection: ffi::DNSServiceRef,
    /// This device's IPv4 addresses, with their interface, sorted.
    addresses: Vec<(u32, Ipv4Addr)>,
    announcement: Option<Announcement>,
    /// The browse; null while disconnected.
    browse: ffi::DNSServiceRef,
    /// Instances seen, by name, then by interface. At most [`MAX_SEEN`].
    instances: HashMap<String, BTreeMap<u32, Lookup>>,
    /// An instance was ignored because `instances` was full: browse again
    /// once there is room, which reports every current instance again.
    overflowed: bool,
    /// Browsing or announcing failed in a callback (local network access
    /// denied, for instance): connect again at the next tick.
    broken: bool,
    /// The last error logged, so that one retried every tick is logged once.
    last_error: Option<ffi::DNSServiceErrorType>,
}

struct Announcement {
    name: CString,
    host: CString,
    port: u16,
    /// Null when not registered (disconnected, or refused).
    service: ffi::DNSServiceRef,
    records: Vec<ffi::DNSRecordRef>,
}

/// Resolving one instance on one interface.
struct Lookup {
    /// The resolve, then the address query; null if it could not start.
    operation: ffi::DNSServiceRef,
    /// Zero until resolved.
    port: u16,
    addresses: Vec<Ipv4Addr>,
    /// The callbacks' context, owned (from `Box::into_raw`). A lookup is
    /// dropped only once its operation has ended.
    target: *mut Target,
}

impl Drop for Lookup {
    fn drop(&mut self) {
        // SAFETY: from `Box::into_raw`, freed once, no operation left.
        drop(unsafe { Box::from_raw(self.target) });
    }
}

struct Target {
    looper: *const Looper,
    name: String,
    interface: u32,
}

impl State {
    fn new() -> Self {
        Self {
            connection: ptr::null_mut(),
            addresses: Vec::new(),
            announcement: None,
            browse: ptr::null_mut(),
            instances: HashMap::new(),
            overflowed: false,
            broken: false,
            last_error: None,
        }
    }
}

impl Looper {
    fn run(&self, woken: &UnixStream, commands: &Receiver<Command>) {
        self.state.borrow_mut().addresses = own_addresses();
        self.connect();
        let mut next_tick = Instant::now() + TICK;
        loop {
            let connection = self.state.borrow().connection;
            let daemon = if connection.is_null() {
                -1
            } else {
                // SAFETY: a live connection.
                unsafe { ffi::DNSServiceRefSockFD(connection) }
            };
            let mut fds = [
                libc::pollfd {
                    fd: daemon,
                    events: libc::POLLIN,
                    revents: 0,
                },
                libc::pollfd {
                    fd: woken.as_raw_fd(),
                    events: libc::POLLIN,
                    revents: 0,
                },
            ];
            let timeout = next_tick.saturating_duration_since(Instant::now());
            let timeout = i32::try_from(timeout.as_millis()).unwrap_or(i32::MAX);
            // SAFETY: two valid pollfd entries; a negative fd is ignored.
            if unsafe { libc::poll(fds.as_mut_ptr(), 2, timeout) } < 0 {
                let error = std::io::Error::last_os_error();
                if error.kind() != ErrorKind::Interrupted {
                    log::warn!("Bonjour discovery stopped: {error}");
                    self.disconnect(false);
                    return;
                }
                continue;
            }
            if fds[0].revents != 0 {
                // SAFETY: a live connection; callbacks run on this thread.
                let error = unsafe { ffi::DNSServiceProcessResult(connection) };
                if error != ffi::NO_ERROR {
                    log::info!("Bonjour connection lost (error {error}); connecting again");
                    self.disconnect(true);
                } else if self.state.borrow().broken {
                    self.disconnect(true);
                }
            }
            if fds[1].revents != 0 && !self.obey(woken, commands) {
                self.disconnect(false);
                return;
            }
            if Instant::now() >= next_tick {
                self.tick();
                next_tick = Instant::now() + TICK;
            }
        }
    }

    /// Carry out the pending commands. False when the thread must stop.
    fn obey(&self, woken: &UnixStream, commands: &Receiver<Command>) -> bool {
        let mut buffer = [0; 64];
        loop {
            match (&*woken).read(&mut buffer) {
                // The other end is gone: nobody can send commands.
                Ok(0) => return false,
                Ok(_) => {}
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(_) => break,
            }
        }
        while let Ok(command) = commands.try_recv() {
            match command {
                Command::Announce { name, host, port } => {
                    let mut state = self.state.borrow_mut();
                    self.withdraw(&mut state);
                    // Fresh, in case they changed within the last tick.
                    state.addresses = own_addresses();
                    state.announcement = Some(Announcement {
                        name,
                        host,
                        port,
                        service: ptr::null_mut(),
                        records: Vec::new(),
                    });
                    self.register(&mut state);
                }
                Command::Withdraw => self.withdraw(&mut self.state.borrow_mut()),
                Command::Stop => return false,
            }
        }
        true
    }

    fn tick(&self) {
        let addresses = own_addresses();
        let moved = {
            let mut state = self.state.borrow_mut();
            let moved = state.addresses != addresses;
            state.addresses = addresses;
            moved
        };
        // After the addresses: connecting registers them.
        if self.state.borrow().connection.is_null() {
            self.connect();
        }
        if moved {
            // The announcer renews the name, which registers the host's
            // records again with the new addresses.
            let _ = self.moved.send(());
        }
    }

    /// Connect to the daemon, browse, and announce the current name if
    /// there is one.
    fn connect(&self) {
        let mut state = self.state.borrow_mut();
        let mut connection = ptr::null_mut();
        // SAFETY: an out pointer.
        let error = unsafe { ffi::DNSServiceCreateConnection(&mut connection) };
        if error != ffi::NO_ERROR {
            log::warn!("cannot reach Bonjour (error {error}); trying again soon");
            return;
        }
        state.connection = connection;
        if !self.browse(&mut state) {
            // SAFETY: a live connection, used no more.
            unsafe { ffi::DNSServiceRefDeallocate(connection) };
            state.connection = ptr::null_mut();
            return;
        }
        self.register(&mut state);
    }

    /// Start browsing on the connection, ending a previous browse. False if
    /// the daemon refused.
    fn browse(&self, state: &mut State) -> bool {
        if !state.browse.is_null() {
            // SAFETY: a live operation of the live connection, replaced
            // below. Allowed inside its own callback.
            unsafe { ffi::DNSServiceRefDeallocate(state.browse) };
            state.browse = ptr::null_mut();
        }
        let mut browse = state.connection;
        // SAFETY: a live connection, strings that outlive the call, and a
        // context (`self`) that outlives the connection.
        let error = unsafe {
            ffi::DNSServiceBrowse(
                &mut browse,
                ffi::FLAGS_SHARE_CONNECTION,
                ffi::INTERFACE_ANY,
                self.regtype.as_ptr(),
                self.domain.as_ptr(),
                browse_reply,
                ptr::from_ref(self).cast_mut().cast(),
            )
        };
        if error != ffi::NO_ERROR {
            log::warn!("cannot browse with Bonjour (error {error}); trying again soon");
            return false;
        }
        state.browse = browse;
        true
    }

    /// Drop the connection and every operation. `report`: tell [`Shared`]
    /// the instances are gone (browsing again finds those still there).
    fn disconnect(&self, report: bool) {
        let names: Vec<String> = {
            let mut state = self.state.borrow_mut();
            if !state.connection.is_null() {
                // SAFETY: a live connection; this ends its operations,
                // which are not used afterwards.
                unsafe { ffi::DNSServiceRefDeallocate(state.connection) };
                state.connection = ptr::null_mut();
            }
            state.browse = ptr::null_mut();
            state.overflowed = false;
            state.broken = false;
            if let Some(announcement) = &mut state.announcement {
                announcement.service = ptr::null_mut();
                announcement.records.clear();
            }
            state.instances.drain().map(|(name, _)| name).collect()
        };
        if report {
            for name in names {
                self.shared.removed(&name);
            }
        }
    }

    /// Register the current announcement: the host's address records, then
    /// the service.
    fn register(&self, state: &mut State) {
        let connection = state.connection;
        let Some(announcement) = &mut state.announcement else {
            return;
        };
        if connection.is_null() {
            return;
        }
        for (interface, address) in &state.addresses {
            let mut record = ptr::null_mut();
            let rdata = address.octets();
            // SAFETY: a live connection; the name and data are copied.
            let error = unsafe {
                ffi::DNSServiceRegisterRecord(
                    connection,
                    &mut record,
                    ffi::FLAGS_UNIQUE,
                    *interface,
                    announcement.host.as_ptr(),
                    ffi::TYPE_A,
                    ffi::CLASS_IN,
                    rdata.len() as u16,
                    rdata.as_ptr().cast(),
                    HOST_TTL,
                    record_reply,
                    ptr::from_ref(self).cast_mut().cast(),
                )
            };
            if error == ffi::NO_ERROR {
                announcement.records.push(record);
            } else {
                log::warn!("Bonjour refused this device's address {address} (error {error})");
            }
        }
        let mut service = connection;
        // SAFETY: a live connection; the strings are copied.
        let error = unsafe {
            ffi::DNSServiceRegister(
                &mut service,
                ffi::FLAGS_SHARE_CONNECTION | ffi::FLAGS_NO_AUTO_RENAME,
                ffi::INTERFACE_ANY,
                announcement.name.as_ptr(),
                self.regtype.as_ptr(),
                self.domain.as_ptr(),
                announcement.host.as_ptr(),
                announcement.port.to_be(),
                0,
                ptr::null(),
                register_reply,
                ptr::from_ref(self).cast_mut().cast(),
            )
        };
        if error == ffi::NO_ERROR {
            announcement.service = service;
        } else {
            log::warn!("Bonjour refused to announce this device (error {error})");
        }
    }

    /// Withdraw the current announcement, if any.
    fn withdraw(&self, state: &mut State) {
        let Some(announcement) = state.announcement.take() else {
            return;
        };
        if state.connection.is_null() {
            return;
        }
        if !announcement.service.is_null() {
            // SAFETY: a live operation of the live connection.
            unsafe { ffi::DNSServiceRefDeallocate(announcement.service) };
        }
        for record in announcement.records {
            // SAFETY: a live record of the live connection.
            unsafe { ffi::DNSServiceRemoveRecord(state.connection, record, 0) };
        }
    }

    /// Browsing found `name` on `interface`: resolve it there.
    fn appeared(&self, name: &str, interface: u32) {
        let mut state = self.state.borrow_mut();
        let connection = state.connection;
        if state.instances.len() >= MAX_SEEN && !state.instances.contains_key(name) {
            state.overflowed = true;
            return;
        }
        let lookups = state.instances.entry(name.to_owned()).or_default();
        if lookups.contains_key(&interface) {
            return;
        }
        let Ok(c_name) = CString::new(name) else {
            return;
        };
        let target = Box::into_raw(Box::new(Target {
            looper: self,
            name: name.to_owned(),
            interface,
        }));
        let mut operation = connection;
        // SAFETY: a live connection; the strings are copied; the target
        // outlives the operation (see `Lookup`).
        let error = unsafe {
            ffi::DNSServiceResolve(
                &mut operation,
                ffi::FLAGS_SHARE_CONNECTION,
                interface,
                c_name.as_ptr(),
                self.regtype.as_ptr(),
                self.domain.as_ptr(),
                resolve_reply,
                target.cast(),
            )
        };
        if error != ffi::NO_ERROR {
            log::debug!("Bonjour cannot resolve an instance (error {error})");
            operation = ptr::null_mut();
        }
        lookups.insert(
            interface,
            Lookup {
                operation,
                port: 0,
                addresses: Vec::new(),
                target,
            },
        );
    }

    /// Browsing lost `name` on `interface`.
    fn disappeared(&self, name: &str, interface: u32) {
        let remaining = {
            let mut state = self.state.borrow_mut();
            let Some(lookups) = state.instances.get_mut(name) else {
                return;
            };
            if let Some(lookup) = lookups.remove(&interface) {
                stop(&lookup);
            }
            let remaining = addresses(lookups);
            if lookups.is_empty() {
                state.instances.remove(name);
            }
            if state.overflowed && state.instances.len() < MAX_SEEN {
                state.overflowed = false;
                // A failure is logged; reconnecting browses again.
                self.browse(&mut state);
            }
            remaining
        };
        self.report(name, remaining);
    }

    /// Browsing or announcing failed: log it (once while it repeats) and
    /// connect again at the next tick.
    fn failed(&self, what: &str, error: ffi::DNSServiceErrorType) {
        let mut state = self.state.borrow_mut();
        if state.last_error != Some(error) {
            log::warn!("Bonjour {what} failed: error {error}{}", denied(error));
            state.last_error = Some(error);
        }
        state.broken = true;
    }

    /// Tell [`Shared`] where the instance `name` is now. No address left
    /// counts as gone, as [`Shared::resolved`] ignores empty lists, so that
    /// nothing probes an address Bonjour withdrew.
    fn report(&self, name: &str, addresses: Vec<SocketAddr>) {
        if addresses.is_empty() {
            self.shared.removed(name);
        } else {
            self.shared.resolved(name, addresses);
        }
    }

    /// The instance `target` resolved to `host` and `port`: ask for the
    /// host's addresses on the same interface.
    fn resolved(&self, target: &Target, host: &CStr, port: u16) {
        let mut state = self.state.borrow_mut();
        let connection = state.connection;
        let Some(lookup) = state
            .instances
            .get_mut(&target.name)
            .and_then(|lookups| lookups.get_mut(&target.interface))
        else {
            return;
        };
        // The resolve is done: one answer is enough.
        stop(lookup);
        lookup.operation = ptr::null_mut();
        lookup.port = port;
        let mut operation = connection;
        // SAFETY: a live connection; the host is copied; the target
        // outlives the operation.
        let error = unsafe {
            ffi::DNSServiceGetAddrInfo(
                &mut operation,
                ffi::FLAGS_SHARE_CONNECTION,
                target.interface,
                ffi::PROTOCOL_IPV4,
                host.as_ptr(),
                address_reply,
                lookup.target.cast(),
            )
        };
        if error == ffi::NO_ERROR {
            lookup.operation = operation;
        } else {
            log::debug!("Bonjour cannot look up an instance's host (error {error})");
        }
    }

    /// The host of `target` gained (`added`) or lost `address`.
    fn address(&self, target: &Target, address: Ipv4Addr, added: bool) {
        let addresses = {
            let mut state = self.state.borrow_mut();
            let Some(lookups) = state.instances.get_mut(&target.name) else {
                return;
            };
            let Some(lookup) = lookups.get_mut(&target.interface) else {
                return;
            };
            if added && !lookup.addresses.contains(&address) {
                lookup.addresses.push(address);
            } else if !added {
                lookup.addresses.retain(|known| *known != address);
            }
            addresses(lookups)
        };
        self.report(&target.name, addresses);
    }
}

/// End a lookup's operation.
fn stop(lookup: &Lookup) {
    if !lookup.operation.is_null() {
        // SAFETY: a live operation of the live connection, not used again
        // (the caller replaces or drops the lookup). Allowed inside its own
        // callback.
        unsafe { ffi::DNSServiceRefDeallocate(lookup.operation) };
    }
}

/// An instance's addresses over all interfaces, in a stable order.
fn addresses(lookups: &BTreeMap<u32, Lookup>) -> Vec<SocketAddr> {
    let mut all: Vec<SocketAddr> = Vec::new();
    for lookup in lookups.values().filter(|lookup| lookup.port != 0) {
        for address in &lookup.addresses {
            let address = SocketAddr::new(IpAddr::V4(*address), lookup.port);
            if !all.contains(&address) {
                all.push(address);
            }
        }
    }
    all
}

/// This device's IPv4 addresses, on interfaces that run and can carry
/// mDNS (not loopback, not point-to-point like VPNs or cellular), sorted.
fn own_addresses() -> Vec<(u32, Ipv4Addr)> {
    let interfaces = if_addrs::get_if_addrs().unwrap_or_else(|error| {
        log::warn!("cannot list network interfaces: {error}");
        Vec::new()
    });
    let mut addresses: Vec<(u32, Ipv4Addr)> = interfaces
        .into_iter()
        .filter(|interface| {
            !interface.is_loopback() && !interface.is_p2p() && interface.is_oper_up()
        })
        .filter_map(|interface| match (interface.index, interface.ip()) {
            (Some(index), IpAddr::V4(address)) => Some((index, address)),
            _ => None,
        })
        .collect();
    addresses.sort();
    addresses.dedup();
    addresses
}

fn denied(error: ffi::DNSServiceErrorType) -> &'static str {
    if error == ffi::ERROR_POLICY_DENIED {
        " (local network access denied)"
    } else {
        ""
    }
}

// The callbacks run inside `DNSServiceProcessResult`, on the thread, while
// nothing borrows the state.

unsafe extern "C" fn browse_reply(
    _operation: ffi::DNSServiceRef,
    flags: ffi::DNSServiceFlags,
    interface: u32,
    error: ffi::DNSServiceErrorType,
    name: *const c_char,
    _regtype: *const c_char,
    _domain: *const c_char,
    context: *mut c_void,
) {
    // SAFETY: the context is the looper, which outlives the connection.
    let looper = unsafe { &*context.cast::<Looper>() };
    if error != ffi::NO_ERROR {
        looper.failed("browsing", error);
        return;
    }
    // SAFETY: a C string for the duration of the call.
    let name = unsafe { CStr::from_ptr(name) };
    let Ok(name) = name.to_str() else {
        return;
    };
    if flags & ffi::FLAGS_ADD != 0 {
        looper.appeared(name, interface);
    } else {
        looper.disappeared(name, interface);
    }
}

unsafe extern "C" fn resolve_reply(
    _operation: ffi::DNSServiceRef,
    _flags: ffi::DNSServiceFlags,
    _interface: u32,
    error: ffi::DNSServiceErrorType,
    _fullname: *const c_char,
    host: *const c_char,
    port: u16,
    _txt_len: u16,
    _txt: *const u8,
    context: *mut c_void,
) {
    if error != ffi::NO_ERROR {
        log::debug!("Bonjour could not resolve an instance: error {error}");
        return;
    }
    // SAFETY: the context is the lookup's target, which outlives the
    // operation, and its looper outlives every lookup; the host is a C
    // string for the duration of the call.
    let (target, host) = unsafe { (&*context.cast::<Target>(), CStr::from_ptr(host)) };
    // SAFETY: see above.
    let looper = unsafe { &*target.looper };
    looper.resolved(target, host, u16::from_be(port));
}

unsafe extern "C" fn address_reply(
    _operation: ffi::DNSServiceRef,
    flags: ffi::DNSServiceFlags,
    _interface: u32,
    error: ffi::DNSServiceErrorType,
    _host: *const c_char,
    address: *const libc::sockaddr,
    _ttl: u32,
    context: *mut c_void,
) {
    if error != ffi::NO_ERROR || address.is_null() {
        return;
    }
    // SAFETY: a socket address for the duration of the call, an IPv4 one
    // when its family says so.
    let address = unsafe {
        if i32::from((*address).sa_family) != libc::AF_INET {
            return;
        }
        let address = &*address.cast::<libc::sockaddr_in>();
        Ipv4Addr::from(u32::from_be(address.sin_addr.s_addr))
    };
    // SAFETY: as in `resolve_reply`.
    let target = unsafe { &*context.cast::<Target>() };
    // SAFETY: as in `resolve_reply`.
    let looper = unsafe { &*target.looper };
    looper.address(target, address, flags & ffi::FLAGS_ADD != 0);
}

unsafe extern "C" fn register_reply(
    _operation: ffi::DNSServiceRef,
    _flags: ffi::DNSServiceFlags,
    error: ffi::DNSServiceErrorType,
    _name: *const c_char,
    _regtype: *const c_char,
    _domain: *const c_char,
    context: *mut c_void,
) {
    // SAFETY: the context is the looper, which outlives the connection.
    let looper = unsafe { &*context.cast::<Looper>() };
    if error == ffi::NO_ERROR {
        log::debug!("announced this device with Bonjour");
        looper.state.borrow_mut().last_error = None;
    } else {
        looper.failed("announcing", error);
    }
}

unsafe extern "C" fn record_reply(
    _connection: ffi::DNSServiceRef,
    _record: ffi::DNSRecordRef,
    _flags: ffi::DNSServiceFlags,
    error: ffi::DNSServiceErrorType,
    context: *mut c_void,
) {
    if error != ffi::NO_ERROR {
        // SAFETY: the context is the looper, which outlives the connection.
        let looper = unsafe { &*context.cast::<Looper>() };
        looper.failed("announcing an address", error);
    }
}

/// The part of `<dns_sd.h>` used here. In libSystem: nothing to link.
#[allow(non_snake_case)]
mod ffi {
    use std::ffi::{c_char, c_int, c_void};

    pub type DNSServiceRef = *mut c_void;
    pub type DNSRecordRef = *mut c_void;
    pub type DNSServiceFlags = u32;
    pub type DNSServiceErrorType = i32;

    pub const NO_ERROR: DNSServiceErrorType = 0;
    pub const ERROR_POLICY_DENIED: DNSServiceErrorType = -65570;
    pub const FLAGS_ADD: DNSServiceFlags = 0x2;
    pub const FLAGS_NO_AUTO_RENAME: DNSServiceFlags = 0x8;
    pub const FLAGS_UNIQUE: DNSServiceFlags = 0x20;
    pub const FLAGS_SHARE_CONNECTION: DNSServiceFlags = 0x4000;
    pub const INTERFACE_ANY: u32 = 0;
    pub const PROTOCOL_IPV4: u32 = 0x1;
    pub const TYPE_A: u16 = 1;
    pub const CLASS_IN: u16 = 1;

    pub type BrowseReply = unsafe extern "C" fn(
        DNSServiceRef,
        DNSServiceFlags,
        u32,
        DNSServiceErrorType,
        *const c_char,
        *const c_char,
        *const c_char,
        *mut c_void,
    );
    pub type ResolveReply = unsafe extern "C" fn(
        DNSServiceRef,
        DNSServiceFlags,
        u32,
        DNSServiceErrorType,
        *const c_char,
        *const c_char,
        u16,
        u16,
        *const u8,
        *mut c_void,
    );
    pub type GetAddrInfoReply = unsafe extern "C" fn(
        DNSServiceRef,
        DNSServiceFlags,
        u32,
        DNSServiceErrorType,
        *const c_char,
        *const libc::sockaddr,
        u32,
        *mut c_void,
    );
    pub type RegisterReply = unsafe extern "C" fn(
        DNSServiceRef,
        DNSServiceFlags,
        DNSServiceErrorType,
        *const c_char,
        *const c_char,
        *const c_char,
        *mut c_void,
    );
    pub type RegisterRecordReply = unsafe extern "C" fn(
        DNSServiceRef,
        DNSRecordRef,
        DNSServiceFlags,
        DNSServiceErrorType,
        *mut c_void,
    );

    unsafe extern "C" {
        pub fn DNSServiceCreateConnection(sdRef: *mut DNSServiceRef) -> DNSServiceErrorType;
        pub fn DNSServiceRefSockFD(sdRef: DNSServiceRef) -> c_int;
        pub fn DNSServiceProcessResult(sdRef: DNSServiceRef) -> DNSServiceErrorType;
        pub fn DNSServiceRefDeallocate(sdRef: DNSServiceRef);
        pub fn DNSServiceBrowse(
            sdRef: *mut DNSServiceRef,
            flags: DNSServiceFlags,
            interfaceIndex: u32,
            regtype: *const c_char,
            domain: *const c_char,
            callBack: BrowseReply,
            context: *mut c_void,
        ) -> DNSServiceErrorType;
        pub fn DNSServiceResolve(
            sdRef: *mut DNSServiceRef,
            flags: DNSServiceFlags,
            interfaceIndex: u32,
            name: *const c_char,
            regtype: *const c_char,
            domain: *const c_char,
            callBack: ResolveReply,
            context: *mut c_void,
        ) -> DNSServiceErrorType;
        pub fn DNSServiceGetAddrInfo(
            sdRef: *mut DNSServiceRef,
            flags: DNSServiceFlags,
            interfaceIndex: u32,
            protocol: u32,
            hostname: *const c_char,
            callBack: GetAddrInfoReply,
            context: *mut c_void,
        ) -> DNSServiceErrorType;
        pub fn DNSServiceRegister(
            sdRef: *mut DNSServiceRef,
            flags: DNSServiceFlags,
            interfaceIndex: u32,
            name: *const c_char,
            regtype: *const c_char,
            domain: *const c_char,
            host: *const c_char,
            port: u16,
            txtLen: u16,
            txtRecord: *const c_void,
            callBack: RegisterReply,
            context: *mut c_void,
        ) -> DNSServiceErrorType;
        pub fn DNSServiceRegisterRecord(
            sdRef: DNSServiceRef,
            RecordRef: *mut DNSRecordRef,
            flags: DNSServiceFlags,
            interfaceIndex: u32,
            fullname: *const c_char,
            rrtype: u16,
            rrclass: u16,
            rdlen: u16,
            rdata: *const c_void,
            ttl: u32,
            callBack: RegisterRecordReply,
            context: *mut c_void,
        ) -> DNSServiceErrorType;
        pub fn DNSServiceRemoveRecord(
            sdRef: DNSServiceRef,
            RecordRef: DNSRecordRef,
            flags: DNSServiceFlags,
        ) -> DNSServiceErrorType;
    }
}
