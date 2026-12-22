import Darwin
import Foundation
import Network
import NetworkExtension
import os

/// Joins the temporary hotspot of an Android device for one transfer. iOS
/// asks the user to confirm, and forgets the network when they leave it.
///
/// All state belongs to `queue`. Nothing here logs the name or password.
final class AndroidHotspot: @unchecked Sendable {
  enum Failure: LocalizedError {
    case cancelled, declined, notJoined
    case refused(code: Int)

    var errorDescription: String? {
      switch self {
      case .cancelled: return "Joining the other device's Wi-Fi was cancelled"
      case .declined: return "Joining the other device's Wi-Fi was declined"
      case .notJoined: return "The other device's Wi-Fi could not be joined"
      case .refused(let code): return "iOS refused to join the other device's Wi-Fi (\(code))"
      }
    }
  }

  private let queue = DispatchQueue(label: "tape.android-hotspot")
  private var join: HotspotJoin?

  /// Replaces any earlier join. Completes with the IPv4 address of the
  /// hotspot's gateway once connections to it can be opened.
  func start(id: UInt64, ssid: String, password: String, completion: @escaping (Result<String, Error>) -> Void) {
    queue.async { [self] in
      join?.stop()
      let next = HotspotJoin(id: id, ssid: ssid, queue: queue, completion: completion) { [weak self] in
        self?.join?.ssid == ssid
      }
      join = next
      next.start(password: password)
    }
  }

  /// Leaves the hotspot, or gives up joining it, if another attempt has not
  /// replaced it.
  func stop(id: UInt64) {
    queue.async { [self] in
      guard let join, join.id == id else { return }
      join.stop()
      self.join = nil
    }
  }
}

private final class HotspotJoin: @unchecked Sendable {
  /// Joining, then waiting for DHCP. Starts once the user has confirmed.
  private static let timeout: TimeInterval = 30
  private static let interval: TimeInterval = 0.5
  private static let log = Logger(subsystem: "tape", category: "hotspot")

  let id: UInt64
  let ssid: String
  private let queue: DispatchQueue
  private var completion: ((Result<String, Error>) -> Void)?
  /// Whether the current attempt is at the same network.
  private let wanted: () -> Bool
  private var asked = false
  private var stopped = false
  private let monitor = NWPathMonitor(requiredInterfaceType: .wifi)
  /// The gateway of the network being left, until it is gone.
  private var previous: String?

  init(
    id: UInt64, ssid: String, queue: DispatchQueue, completion: @escaping (Result<String, Error>) -> Void,
    wanted: @escaping () -> Bool
  ) {
    self.id = id
    self.wanted = wanted
    self.ssid = ssid
    self.queue = queue
    self.completion = completion
  }

  func start(password: String) {
    monitor.pathUpdateHandler = { [weak self] _ in self?.pathChanged(password: password) }
    monitor.start(queue: queue)
  }

  private func pathChanged(password: String) {
    guard !stopped else { return }
    let gateway = reachableGateway()
    if !asked {
      // The first update describes the network this device is about to leave.
      asked = true
      previous = gateway
      apply(password: password)
    } else if gateway == nil {
      previous = nil
    }
  }

  private func apply(password: String) {
    let configuration = NEHotspotConfiguration(ssid: ssid, passphrase: password, isWEP: false)
    configuration.joinOnce = true
    NEHotspotConfigurationManager.shared.apply(configuration) { [self] error in
      let code = (error as NSError?).map { ($0.domain, $0.code) }
      queue.async { self.applied(code) }
    }
  }

  func stop() {
    guard !stopped else { return }
    stopped = true
    monitor.cancel()
    NEHotspotConfigurationManager.shared.removeConfiguration(forSSID: ssid)
    finish(.failure(AndroidHotspot.Failure.cancelled))
  }

  private func finish(_ result: Result<String, Error>) {
    let report = completion
    completion = nil
    report?(result)
  }

  private func fail(_ failure: AndroidHotspot.Failure) {
    finish(.failure(failure))
    stop()
  }

  private func applied(_ error: (domain: String, code: Int)?) {
    guard !stopped else {
      // Stopped while iOS was asking: it may have joined since. A new
      // attempt at the same network keeps it.
      if !wanted() { NEHotspotConfigurationManager.shared.removeConfiguration(forSSID: ssid) }
      return
    }
    if let error {
      let known = error.domain == NEHotspotConfigurationErrorDomain ? NEHotspotConfigurationError(rawValue: error.code) : nil
      switch known {
      case .alreadyAssociated: previous = nil
      case .userDenied: return fail(.declined)
      default: return fail(.refused(code: error.code))
      }
    }
    confirm(until: Date() + Self.timeout, last: nil)
  }

  /// iOS reports success before it has joined, and even when it could not. It
  /// only tells the network's name to apps that may know the location. So wait
  /// for a gateway other than the previous network's, that two checks in a row
  /// agree on. A wrong one does no harm: the other device must know the code.
  private func confirm(until deadline: Date, last: String?) {
    guard !stopped else { return }
    let gateway = reachableGateway()
    if gateway == nil { previous = nil }
    if let gateway, gateway == last, gateway != previous {
      Self.log.info("joined")
      return finish(.success(gateway))
    }
    guard Date() < deadline else {
      let path = monitor.currentPath
      Self.log.error("not joined: path \(String(describing: path.status), privacy: .public), \(path.gateways.count) gateways, usable \(gateway != nil), previous \(gateway != nil && gateway == self.previous)")
      return fail(.notJoined)
    }
    queue.asyncAfter(deadline: .now() + Self.interval) {
      self.confirm(until: deadline, last: gateway)
    }
  }

  private func reachableGateway() -> String? {
    let path = monitor.currentPath
    guard let interface = path.availableInterfaces.first(where: { $0.type == .wifi }) else { return nil }
    for case .hostPort(.ipv4(let address), _) in path.gateways {
      let bytes = address.rawValue
      if Self.hasRoute(to: bytes, through: interface) {
        return bytes.map(String.init).joined(separator: ".")
      }
    }
    return nil
  }

  /// Connecting a UDP socket looks up the route and sends nothing.
  private static func hasRoute(to gateway: Data, through interface: NWInterface) -> Bool {
    let descriptor = socket(AF_INET, SOCK_DGRAM, 0)
    guard descriptor >= 0 else { return false }
    defer { close(descriptor) }
    var index = UInt32(interface.index)
    guard setsockopt(descriptor, IPPROTO_IP, IP_BOUND_IF, &index, socklen_t(MemoryLayout<UInt32>.size)) == 0 else { return false }
    var address = sockaddr_in()
    address.sin_len = UInt8(MemoryLayout<sockaddr_in>.size)
    address.sin_family = sa_family_t(AF_INET)
    address.sin_port = UInt16(9).bigEndian
    withUnsafeMutableBytes(of: &address.sin_addr) { _ = gateway.copyBytes(to: $0) }
    return withUnsafePointer(to: &address) {
      $0.withMemoryRebound(to: sockaddr.self, capacity: 1) {
        connect(descriptor, $0, socklen_t(MemoryLayout<sockaddr_in>.size)) == 0
      }
    }
  }
}
