import Foundation
import Network
import os

/// Carries one invitation between an Apple device and another, over the network they
/// share or over peer-to-peer Wi-Fi when they share none.
///
/// Rust speaks TCP to 127.0.0.1:42871 on both devices. The host advertises a
/// temporary Bonjour service and relays each guest to Rust's listener. The
/// guest listens on that port and relays Rust's connection to the service.
/// The relay sees only the bytes of Rust's authenticated TLS session.
///
/// All state belongs to `queue`, which also runs every Network callback.
final class ApplePeer: @unchecked Sendable {
  static let address = "127.0.0.1"

  enum Failure: LocalizedError {
    case cancelled, timedOut, localNetworkDenied
    case unavailable(NWError)

    var errorDescription: String? {
      switch self {
      case .cancelled: return "The direct connection was cancelled"
      case .timedOut: return "The direct connection could not start in time"
      case .localNetworkDenied: return "Tape has no access to the local network. Allow it in Settings, Privacy & Security, Local Network"
      case .unavailable(let error): return "The direct connection could not start: \(error)"
      }
    }
  }

  private let queue = DispatchQueue(label: "tape.apple-peer")
  private let port: NWEndpoint.Port
  private var session: PeerSession?
  /// Listeners and browsers still closing. A new session waits for them, so
  /// that the port and the service name are free.
  private let closing = DispatchGroup()

  init(port: UInt16 = 42871) {
    self.port = NWEndpoint.Port(rawValue: port)!
  }

  /// Replaces any earlier session. Completes with the loopback address once
  /// the service is advertised (host) or the local port listens (guest).
  func start(id: UInt64, service: String, hosting: Bool, completion: @escaping (Result<String, Error>) -> Void) {
    queue.async { [self] in
      session?.stop()
      let next = PeerSession(id: id, name: service, hosting: hosting, port: port, queue: queue, closing: closing) { result in
        completion(result.map { Self.address })
      }
      session = next
      closing.notify(queue: queue) { next.start() }
    }
  }

  /// Ends this session, its connections and a start in progress, if another
  /// has not replaced it.
  func stop(id: UInt64) {
    queue.async { [self] in
      guard let session, session.id == id else { return }
      session.stop()
      self.session = nil
    }
  }
}

private let log = Logger(subsystem: "tape", category: "apple-peer")

private final class PeerSession: @unchecked Sendable {
  private static let serviceType = "_tape-share._tcp"
  /// Includes the time the user takes to answer the local network prompt.
  private static let startTimeout: TimeInterval = 30
  /// As many handshakes as Rust runs at once.
  private static let maxRelays = 4

  let id: UInt64
  private let name: String
  private let hosting: Bool
  private let port: NWEndpoint.Port
  private let queue: DispatchQueue
  private let closing: DispatchGroup
  private var onStart: ((Result<Void, Error>) -> Void)?

  private var stopped = false
  private var lastError: NWError?
  private var listener: NWListener?
  private var browser: NWBrowser?
  /// The host's service, once the guest has found it.
  private var service: NWEndpoint?
  /// Rust's connection on the guest, until the service is found.
  private var pending: NWConnection?
  private var relays: [ObjectIdentifier: Relay] = [:]

  init(
    id: UInt64, name: String, hosting: Bool, port: NWEndpoint.Port, queue: DispatchQueue, closing: DispatchGroup,
    onStart: @escaping (Result<Void, Error>) -> Void
  ) {
    self.id = id
    self.name = name
    self.hosting = hosting
    self.port = port
    self.queue = queue
    self.closing = closing
    self.onStart = onStart
  }

  func start() {
    guard !stopped else { return }
    queue.asyncAfter(deadline: .now() + Self.startTimeout) { [weak self] in
      guard let self, self.onStart != nil else { return }
      self.fail(self.lastError.map(Self.failure) ?? ApplePeer.Failure.timedOut)
    }
    listen()
    if !hosting { browse() }
  }

  func stop() {
    guard !stopped else { return }
    stopped = true
    listener?.cancel()
    browser?.cancel()
    pending?.forceCancel()
    pending = nil
    for relay in relays.values { relay.finish(abruptly: true) }
    relays = [:]
    started(.failure(ApplePeer.Failure.cancelled))
  }

  private func started(_ result: Result<Void, Error>) {
    let report = onStart
    onStart = nil
    report?(result)
  }

  private func fail(_ error: Error) {
    started(.failure(error))
    stop()
  }

  private static func failure(_ error: NWError) -> ApplePeer.Failure {
    if case .dns(let code) = error, code == DNSServiceErrorType(kDNSServiceErr_PolicyDenied) {
      return .localNetworkDenied
    }
    return .unavailable(error)
  }

  // MARK: Listening

  private func listen() {
    let listener: NWListener
    do {
      listener = try NWListener(using: hosting ? Self.peerParameters() : localListenerParameters())
    } catch {
      return fail((error as? NWError).map(Self.failure) ?? error)
    }
    if hosting {
      var service = NWListener.Service(name: name, type: Self.serviceType, domain: "local.")
      // The guest looks for this exact name.
      service.noAutoRename = true
      listener.service = service
      listener.serviceRegistrationUpdateHandler = { [weak self] change in
        if case .add = change { self?.started(.success(())) }
      }
    }
    listener.newConnectionHandler = { [weak self] connection in
      guard let self, !self.stopped else { return connection.forceCancel() }
      if self.hosting { self.welcome(guest: connection) } else { self.dial(from: connection) }
    }
    closing.enter()
    listener.stateUpdateHandler = { [weak self, weak listener, closing] state in
      switch state {
      case .ready:
        if let self, !self.hosting { self.started(.success(())) }
      case .waiting(let error):
        self?.lastError = error
      case .failed(let error):
        listener?.cancel()
        self?.listenerFailed(error)
      case .cancelled:
        listener?.stateUpdateHandler = nil
        closing.leave()
      default: break
      }
    }
    self.listener = listener
    listener.start(queue: queue)
  }

  /// iOS closes listeners of an app it suspends: once started, listen again.
  private func listenerFailed(_ error: NWError) {
    log.error("listener failed: \(error, privacy: .public)")
    guard !stopped else { return }
    guard onStart == nil else { return fail(Self.failure(error)) }
    retry { $0.listen() }
  }

  private func retry(_ action: @escaping (PeerSession) -> Void) {
    queue.asyncAfter(deadline: .now() + 1) { [weak self] in
      guard let self, !self.stopped else { return }
      action(self)
    }
  }

  // MARK: Host

  private func welcome(guest: NWConnection) {
    relay(local: NWConnection(to: .hostPort(host: .ipv4(.loopback), port: port), using: Self.localParameters()), remote: guest,
      guestSpeaksFirst: true)
  }

  // MARK: Guest

  private func browse() {
    let browser = NWBrowser(for: .bonjour(type: Self.serviceType, domain: "local."), using: Self.peerParameters())
    browser.browseResultsChangedHandler = { [weak self] results, _ in
      guard let self, !self.stopped else { return }
      self.service = results.map(\.endpoint).first {
        if case .service(let name, _, _, _) = $0 { return name == self.name }
        return false
      }
      if self.service != nil, let local = self.pending {
        self.pending = nil
        self.dial(from: local)
      }
    }
    closing.enter()
    browser.stateUpdateHandler = { [weak self, weak browser, closing] state in
      switch state {
      case .waiting(let error):
        log.info("discovery waiting: \(error, privacy: .public)")
      case .failed(let error):
        log.error("discovery failed: \(error, privacy: .public)")
        browser?.cancel()
        self?.retry { $0.browse() }
      case .cancelled:
        browser?.stateUpdateHandler = nil
        closing.leave()
      default: break
      }
    }
    self.browser = browser
    browser.start(queue: queue)
  }

  private func dial(from local: NWConnection) {
    if let service {
      return relay(local: local, remote: NWConnection(to: service, using: Self.peerParameters()),
        guestSpeaksFirst: false)
    }
    // Rust dials once at a time: a second connection means it left the first.
    // It also decides how long to look, and stops this session after that.
    pending?.forceCancel()
    pending = local
  }

  // MARK: Relays

  private func relay(local: NWConnection, remote: NWConnection, guestSpeaksFirst: Bool) {
    guard relays.count < Self.maxRelays else {
      local.forceCancel()
      remote.forceCancel()
      return
    }
    let relay = Relay(local: local, remote: remote, queue: queue, guestSpeaksFirst: guestSpeaksFirst) { [weak self] relay in
      self?.relays[ObjectIdentifier(relay)] = nil
    }
    relays[ObjectIdentifier(relay)] = relay
    relay.start()
  }

  // MARK: Parameters

  private static func tcp() -> NWProtocolTCP.Options {
    let tcp = NWProtocolTCP.Options()
    tcp.noDelay = true
    // Notice a device that went out of range.
    tcp.enableKeepalive = true
    tcp.keepaliveIdle = 10
    tcp.keepaliveInterval = 5
    tcp.keepaliveCount = 4
    tcp.connectionDropTime = 30
    return tcp
  }

  private static func peerParameters() -> NWParameters {
    let parameters = NWParameters(tls: nil, tcp: tcp())
    parameters.includePeerToPeer = true
    parameters.prohibitedInterfaceTypes = [.cellular]
    parameters.preferNoProxies = true
    return parameters
  }

  private static func localParameters() -> NWParameters {
    let parameters = NWParameters(tls: nil, tcp: tcp())
    parameters.requiredInterfaceType = .loopback
    parameters.preferNoProxies = true
    return parameters
  }

  private func localListenerParameters() -> NWParameters {
    let parameters = Self.localParameters()
    parameters.requiredLocalEndpoint = .hostPort(host: .ipv4(.loopback), port: port)
    parameters.allowLocalEndpointReuse = true
    return parameters
  }
}

/// Copies bytes both ways between two connections. Each direction reads its
/// next chunk only after the other connection took the previous one, so a
/// slow receiver slows the sender. The end of one direction leaves the other
/// open.
private final class Relay: @unchecked Sendable {
  private static let connectTimeout: TimeInterval = 20
  private static let chunk = 256 * 1024

  private let local: NWConnection
  private let remote: NWConnection
  private let queue: DispatchQueue
  private let onFinish: (Relay) -> Void
  /// Network opens several connections to a service and keeps the fastest. The
  /// host dials Rust only for the one that carries the start of a handshake.
  private let guestSpeaksFirst: Bool
  private var opening: Data?
  private var connecting = 2
  private var copying = 2
  private var finished = false

  init(local: NWConnection, remote: NWConnection, queue: DispatchQueue, guestSpeaksFirst: Bool, onFinish: @escaping (Relay) -> Void) {
    self.guestSpeaksFirst = guestSpeaksFirst
    self.local = local
    self.remote = remote
    self.queue = queue
    self.onFinish = onFinish
  }

  func start() {
    for connection in [local, remote] {
      connection.stateUpdateHandler = { [weak self, weak connection] state in
        guard let self, let connection else { return }
        self.changed(connection, to: state)
      }
    }
    remote.start(queue: queue)
    if !guestSpeaksFirst { local.start(queue: queue) }
    queue.asyncAfter(deadline: .now() + Self.connectTimeout) { [weak self] in
      guard let self, self.connecting > 0 else { return }
      self.finish(abruptly: true)
    }
  }

  private func changed(_ connection: NWConnection, to state: NWConnection.State) {
    switch state {
    case .ready:
      connecting -= 1
      if connecting == 0 {
        copy(from: local, to: remote)
        if let opening { deliver(opening, from: remote, to: local) } else { copy(from: remote, to: local) }
        opening = nil
      } else if guestSpeaksFirst {
        awaitGuest()
      }
    case .waiting:
      // Refused or not reachable yet: Rust binds its port only after the
      // host started, and a host that restarted has a new port.
      queue.asyncAfter(deadline: .now() + 0.25) { [weak self, weak connection] in
        guard let self, !self.finished, let connection, case .waiting = connection.state else { return }
        connection.restart()
      }
    case .failed(let error):
      log.info("connection failed: \(error, privacy: .public)")
      finish(abruptly: true)
    default: break
    }
  }

  private func awaitGuest() {
    remote.receive(minimumIncompleteLength: 1, maximumLength: Self.chunk) { [self] data, _, ended, error in
      guard !finished else { return }
      guard let data, !ended, error == nil else { return finish(abruptly: true) }
      opening = data
      local.start(queue: queue)
    }
  }

  private func copy(from source: NWConnection, to destination: NWConnection) {
    source.receive(minimumIncompleteLength: 1, maximumLength: Self.chunk) { [self] data, _, ended, error in
      guard !finished else { return }
      guard error == nil else { return finish(abruptly: true) }
      deliver(data, ended: ended, from: source, to: destination)
    }
  }

  /// The end is sent alone: Network does not finish sending bytes that carry it,
  /// and both would be lost.
  private func deliver(_ data: Data?, ended: Bool = false, from source: NWConnection, to destination: NWConnection) {
    let isEnd = ended && data == nil
    destination.send(
      content: data, contentContext: isEnd ? .finalMessage : .defaultMessage, isComplete: isEnd,
      completion: .contentProcessed { [self] error in
        guard !finished else { return }
        guard error == nil else { return finish(abruptly: true) }
        guard ended else { return copy(from: source, to: destination) }
        guard isEnd else { return deliver(nil, ended: true, from: source, to: destination) }
        copying -= 1
        if copying == 0 { finish(abruptly: false) }
      })
  }

  /// An abrupt end resets both connections, so that neither side takes it
  /// for the end of the stream.
  func finish(abruptly: Bool) {
    guard !finished else { return }
    finished = true
    for connection in [local, remote] {
      connection.stateUpdateHandler = nil
      if abruptly { connection.forceCancel() } else { connection.cancel() }
    }
    onFinish(self)
  }
}
