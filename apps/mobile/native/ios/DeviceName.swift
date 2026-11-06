import UIKit

enum TapeDeviceName {
  /// iOS 16+ exposes a generic name unless Apple grants the user-assigned
  /// device name entitlement. Never use this value as device identity.
  static func current() -> String {
    UIDevice.current.name
  }
}
