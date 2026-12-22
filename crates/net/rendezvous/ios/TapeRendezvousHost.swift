import Foundation

/// The direct connections Rust asks for to reach another device (ADR 0019).
public final class TapeRendezvousHost: NativeLinks, @unchecked Sendable {
  public static func install() { installNativeLinks(links: TapeRendezvousHost()) }

  private let peer = ApplePeer()
  private let hotspot = AndroidHotspot()
  private let signal = HotspotSignal()

  public func openLink(id: UInt64, link: Link, reply: LinkReply) throws {
    let connected: (Result<String, Error>) -> Void = { result in
      switch result {
      case .success(let address): reply.opened(address: address)
      case .failure(let error): reply.failed(reason: error.localizedDescription)
      }
    }
    switch link {
    case .applePeer(let service, let hosting):
      peer.start(id: id, service: service, hosting: hosting, completion: connected)
    case .joinHotspot(let ssid, let passphrase):
      hotspot.start(id: id, ssid: ssid, password: passphrase, completion: connected)
    case .awaitSignal(let uuid):
      signal.start(id: id, signal: uuid) { result in
        switch result {
        case .success: reply.opened(address: nil)
        case .failure(let error): reply.failed(reason: error.localizedDescription)
        }
      }
    case .hostHotspot:
      reply.failed(reason: "iOS cannot open a Wi-Fi network")
    }
  }

  public func closeLink(id: UInt64) throws {
    peer.stop(id: id)
    hotspot.stop(id: id)
    signal.stop(id: id)
  }
}
