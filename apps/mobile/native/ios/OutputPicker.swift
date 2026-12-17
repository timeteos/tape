import AVFoundation
import AVKit
import ExpoModulesCore

/**
 The audio output button, drawn as iOS draws it: the symbol of where the
 sound goes (AirPlay, AirPods, headphones, a car…), lit when it is not the
 phone. The system's picker lies clear over it and opens on a touch.
 */
final class OutputPickerView: ExpoView {
  private let icon = UIImageView()
  private let picker = AVRoutePickerView()
  private var observer: NSObjectProtocol?
  var color: UIColor = .secondaryLabel { didSet { update() } }
  var activeColor: UIColor = .tintColor { didSet { update() } }

  required init(appContext: AppContext? = nil) {
    super.init(appContext: appContext)
    icon.contentMode = .center
    icon.autoresizingMask = [.flexibleWidth, .flexibleHeight]
    icon.frame = bounds
    addSubview(icon)
    picker.tintColor = .clear
    picker.activeTintColor = .clear
    picker.prioritizesVideoDevices = false
    picker.autoresizingMask = [.flexibleWidth, .flexibleHeight]
    picker.frame = bounds
    addSubview(picker)
    observer = NotificationCenter.default.addObserver(
      forName: AVAudioSession.routeChangeNotification, object: nil, queue: .main
    ) { [weak self] _ in self?.update() }
    update()
  }

  override func layoutSubviews() {
    super.layoutSubviews()
    // In the device sheet the button spans the row. Keep its symbol beside the label.
    icon.frame = CGRect(x: 0, y: 0, width: min(44, bounds.width), height: bounds.height)
    picker.frame = bounds
  }

  deinit {
    if let observer { NotificationCenter.default.removeObserver(observer) }
  }

  private func update() {
    let output = AVAudioSession.sharedInstance().currentRoute.outputs.first
    let (names, away) = Self.symbol(for: output)
    let config = UIImage.SymbolConfiguration(pointSize: 23, weight: .regular)
    icon.image = names.lazy.compactMap { UIImage(systemName: $0, withConfiguration: config) }.first
    icon.tintColor = away ? activeColor : color
  }

  /** The symbols to try, most precise first, and whether the sound leaves the phone. */
  private static func symbol(for output: AVAudioSessionPortDescription?) -> ([String], Bool) {
    guard let output else { return (["airplay.audio"], false) }
    let name = output.portName.lowercased()
    switch output.portType {
    case .bluetoothA2DP, .bluetoothLE, .bluetoothHFP:
      if name.contains("airpods max") { return (["airpods.max", "airpodsmax", "headphones"], true) }
      if name.contains("airpods pro") { return (["airpods.pro", "airpodspro", "headphones"], true) }
      if name.contains("airpods") { return (["airpods", "headphones"], true) }
      if name.contains("beats") { return (["beats.headphones", "headphones"], true) }
      return (["headphones"], true)
    case .headphones:
      return (["headphones"], true)
    case .airPlay:
      if name.contains("homepod mini") { return (["homepod.mini.fill", "homepodmini.fill", "airplay.audio"], true) }
      if name.contains("homepod") { return (["homepod.fill", "airplay.audio"], true) }
      if name.contains("apple tv") { return (["appletv.fill", "airplay.audio"], true) }
      return (["airplay.audio"], true)
    case .carAudio:
      return (["car.fill", "car"], true)
    case .HDMI:
      return (["tv"], true)
    case .usbAudio, .lineOut:
      return (["hifispeaker.fill", "hifispeaker"], true)
    default:
      return (["airplay.audio"], false)
    }
  }
}
