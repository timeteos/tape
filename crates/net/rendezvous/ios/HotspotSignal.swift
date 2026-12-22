import CoreBluetooth
import Foundation

/// Waits for an Android device to say over Bluetooth that its temporary access
/// point is open (ADR 0019): iOS hides the Wi-Fi networks nearby from Tape.
/// This device advertises a UUID that both derive from the code. The Android
/// device (`HotspotSignal.kt`) finds it, connects and reads one empty value:
/// the read is the signal. Not every Android device can advertise, so the
/// iPhone does.
///
/// All state belongs to `queue`, where the manager also calls back.
final class HotspotSignal: NSObject, CBPeripheralManagerDelegate, @unchecked Sendable {
  enum Failure: LocalizedError {
    case cancelled, off, denied, unsupported

    var errorDescription: String? {
      switch self {
      case .cancelled: return "Waiting for the other device was cancelled"
      case .off: return "To share with an Android device on another network, turn on Bluetooth."
      case .denied: return "To share with an Android device on another network, allow Bluetooth for Tape in Settings."
      case .unsupported: return "An Android device must be on the same network to receive this."
      }
    }
  }

  /// Also in `HotspotSignal.kt`.
  private static let service = CBUUID(string: "7d1c2f7e-5f0b-4c55-9a53-2f1c9b7e6a10")
  private static let value = CBUUID(string: "7d1c2f7e-5f0b-4c55-9a53-2f1c9b7e6a11")

  private let queue = DispatchQueue(label: "tape.hotspot-signal")
  private var manager: CBPeripheralManager?
  private var id: UInt64?
  private var signal: CBUUID?
  private var completion: ((Result<Void, Error>) -> Void)?

  /// Replaces any earlier one. Completes once the other device has given the
  /// signal. The first time, iOS asks the user to allow Bluetooth.
  func start(id: UInt64, signal: String, completion: @escaping (Result<Void, Error>) -> Void) {
    queue.async { [self] in
      finish(.failure(Failure.cancelled))
      self.id = id
      self.signal = CBUUID(string: signal)
      self.completion = completion
      // The share screen says when Bluetooth is off: no alert.
      manager = CBPeripheralManager(delegate: self, queue: queue, options: [CBPeripheralManagerOptionShowPowerAlertKey: false])
    }
  }

  /// Stops waiting, if another attempt has not replaced this one.
  func stop(id: UInt64) {
    queue.async { [self] in
      if self.id == id { finish(.failure(Failure.cancelled)) }
    }
  }

  private func finish(_ result: Result<Void, Error>) {
    if let old = manager {
      old.delegate = nil
      if old.state == .poweredOn { old.stopAdvertising() }
      // The answer to the read still has to leave: the manager, and with it
      // its service, ends a second later.
      queue.asyncAfter(deadline: .now() + 1) { withExtendedLifetime(old) {} }
    }
    let report = completion
    manager = nil
    id = nil
    signal = nil
    completion = nil
    report?(result)
  }

  func peripheralManagerDidUpdateState(_ peripheral: CBPeripheralManager) {
    guard peripheral === manager else { return }
    switch peripheral.state {
    case .poweredOn:
      let service = CBMutableService(type: Self.service, primary: true)
      service.characteristics = [CBMutableCharacteristic(type: Self.value, properties: .read, value: nil, permissions: .readable)]
      peripheral.removeAllServices()
      peripheral.add(service)
    case .poweredOff: finish(.failure(Failure.off))
    // Still asking the user.
    case .unauthorized where CBManager.authorization == .notDetermined: break
    case .unauthorized: finish(.failure(Failure.denied))
    case .unsupported: finish(.failure(Failure.unsupported))
    // Until the user has answered, or while Bluetooth restarts.
    case .unknown, .resetting: break
    @unknown default: break
    }
  }

  func peripheralManager(_ peripheral: CBPeripheralManager, didAdd service: CBService, error: Error?) {
    guard peripheral === manager, let signal else { return }
    guard error == nil else { return finish(.failure(Failure.unsupported)) }
    peripheral.startAdvertising([CBAdvertisementDataServiceUUIDsKey: [signal]])
  }

  func peripheralManagerDidStartAdvertising(_ peripheral: CBPeripheralManager, error: Error?) {
    guard peripheral === manager, error != nil else { return }
    finish(.failure(Failure.unsupported))
  }

  func peripheralManager(_ peripheral: CBPeripheralManager, didReceiveRead request: CBATTRequest) {
    guard peripheral === manager else { return }
    request.value = Data()
    peripheral.respond(to: request, withResult: .success)
    finish(.success(()))
  }
}
