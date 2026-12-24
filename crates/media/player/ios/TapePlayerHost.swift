import AVFoundation
import MediaPlayer
import UIKit

/// System remote commands that can be handled headlessly before `TapePlayer`
/// exists (e.g. background launch from AirPods or before the first Play).
public enum ColdRemoteCommand: String, Sendable {
  case play
  case pause
  case next
  case previous
}

/// Rust never waits on the audio thread. Only the position snapshot crosses
/// threads synchronously; all AVFoundation and system-control work is on main.
public final class TapePlayerHost: PlayerHost, @unchecked Sendable {
  public static let shared = TapePlayerHost()
  public static func install() { installPlayerHost(host: shared) }
  private var engine: TapePlayer?
  private var owner: Int64?
  /// The preview player beside playback's, and its token.
  private var preview: (token: Int64, player: PreviewPlayer)?
  private var coldRemoteHandler: ((ColdRemoteCommand) -> Void)?
  private let lock = NSLock()
  private var reading: (Int64, UInt64) = (0, 0)

  /// Registers system remote commands (`MPRemoteCommandCenter`) once at app
  /// launch so iOS can deliver AirPods/Bluetooth/Lock Screen commands even
  /// before Rust creates `TapePlayer` (e.g. background relaunch after jetsam,
  /// or right after launch with a persisted tracklist).
  public func registerRemoteControls(onColdCommand: @escaping (ColdRemoteCommand) -> Void) {
    let setup = {
      let alreadyRegistered = self.coldRemoteHandler != nil
      self.coldRemoteHandler = onColdCommand
      if !alreadyRegistered { self.configureControls() }
    }
    if Thread.isMainThread { setup() } else { DispatchQueue.main.async(execute: setup) }
  }

  /// Runs `completion` on the main queue after any already-queued player
  /// commands and audio-session activations have completed.
  public func flush(_ completion: @escaping () -> Void) {
    DispatchQueue.main.async {
      AudioSession.queue.async {
        DispatchQueue.main.async(execute: completion)
      }
    }
  }

  /// Runs `action` on the player `token` names: playback's or the preview.
  private func post(_ token: Int64, _ action: @escaping (any HostedPlayer) -> Void) {
    DispatchQueue.main.async {
      if self.owner == token, let engine = self.engine { action(engine) }
      else if let preview = self.preview, preview.token == token { action(preview.player) }
    }
  }
  private func snapshot(_ token: Int64) -> (UInt64) -> Void {
    { position in self.lock.lock(); self.reading = (token, position); self.lock.unlock() }
  }
  public func create(token: Int64) throws {
    DispatchQueue.main.async {
      self.engine?.release()
      self.owner = token
      self.engine = TapePlayer(emit: { playerEvent(token: token, event: $0) }, snapshot: self.snapshot(token))
    }
  }
  public func createPreview(token: Int64) throws {
    DispatchQueue.main.async {
      self.preview?.player.release()
      self.preview = (token, PreviewPlayer(emit: { playerEvent(token: token, event: $0) }))
    }
  }
  public func setWindow(token: Int64, window: PlayerWindow) throws { post(token) { $0.setWindow(window) } }
  public func play(token: Int64) throws { post(token) { $0.play() } }
  public func pause(token: Int64) throws { post(token) { $0.pause() } }
  public func seek(token: Int64, ms: UInt64) throws { post(token) { $0.seek(ms) } }
  public func stop(token: Int64) throws { post(token) { $0.stop() } }
  public func release(token: Int64) throws {
    post(token) { player in
      player.release()
      if self.owner == token { self.engine = nil; self.owner = nil }
      if self.preview?.token == token { self.preview = nil }
    }
  }
  public func position(token: Int64) throws -> UInt64 {
    lock.lock(); defer { lock.unlock() }
    return reading.0 == token ? reading.1 : 0
  }

  /// Registers process-wide `MPRemoteCommandCenter` handlers once on main.
  /// Routes to the active `TapePlayer` when one exists, ignores remote commands
  /// when only a preview player is active, or falls back to `coldRemoteHandler`
  /// so background/cold AirPods presses can open Rust and resume playback.
  private func configureControls() {
    // Declare the playback category at launch (without activating) so iOS knows
    // Tape is a long-form audio app even during a headless background launch.
    AudioSession.queue.async {
      try? AVAudioSession.sharedInstance().setCategory(.playback, mode: .default, policy: .longFormAudio)
    }
    let center = MPRemoteCommandCenter.shared()
    func bind(_ command: MPRemoteCommand, cold: ColdRemoteCommand?, active: @escaping (TapePlayer) -> PlayerCommand) {
      command.isEnabled = true
      command.addTarget { event in
        let run: () -> MPRemoteCommandHandlerStatus = {
          if let engine = self.engine, !engine.released {
            let value = active(engine)
            diag("remote command \(value) from \(event.command)")
            DispatchQueue.main.async { engine.handleRemoteCommand(value) }
            return .success
          }
          // PreviewPlayer intentionally does not participate in Now Playing / remote commands.
          if self.preview != nil { return .noActionableNowPlayingItem }
          guard let cold, let handler = self.coldRemoteHandler else { return .noActionableNowPlayingItem }
          diag("cold remote command \(cold.rawValue) from \(event.command)")
          handler(cold)
          return .success
        }
        return Thread.isMainThread ? run() : DispatchQueue.main.sync(execute: run)
      }
    }
    bind(center.playCommand, cold: .play) { _ in .play }
    bind(center.pauseCommand, cold: .pause) { _ in .pause }
    bind(center.togglePlayPauseCommand, cold: .play) { $0.desired ? .pause : .play }
    bind(center.nextTrackCommand, cold: .next) { _ in .next }
    bind(center.previousTrackCommand, cold: .previous) { _ in .previous }
    bind(center.stopCommand, cold: nil) { _ in .stop }
    center.changePlaybackPositionCommand.isEnabled = true
    center.changePlaybackPositionCommand.addTarget { event in
      guard let seconds = (event as? MPChangePlaybackPositionCommandEvent)?.positionTime,
            seconds.isFinite else { return .commandFailed }
      let ms = UInt64(max(0, min(seconds * 1000, Double(Int64.max))))
      let run: () -> MPRemoteCommandHandlerStatus = {
        guard let engine = self.engine, !engine.released else { return .noActionableNowPlayingItem }
        DispatchQueue.main.async { engine.handleRemoteSeek(ms) }
        return .success
      }
      return Thread.isMainThread ? run() : DispatchQueue.main.sync(execute: run)
    }
  }
}

/// What the host drives: playback's player or the preview's.
protocol HostedPlayer: AnyObject {
  func setWindow(_ window: PlayerWindow)
  func play()
  func pause()
  func seek(_ ms: UInt64)
  func stop()
  func release()
}

/// The app's audio session, which both players use: activated for the first
/// that plays, released once neither needs it. Its calls block, so they run
/// on its queue, in order, never on the main thread.
enum AudioSession {
  static let queue = DispatchQueue(label: "tape.player.audio-session")
  /// The players holding the session; read and written on `queue` only.
  private static var users = Set<ObjectIdentifier>()

  /// On `queue`: the session for `user`, made active.
  static func acquire(_ user: AnyObject) throws {
    try AVAudioSession.sharedInstance().setCategory(.playback, mode: .default, policy: .longFormAudio)
    try AVAudioSession.sharedInstance().setActive(true)
    users.insert(ObjectIdentifier(user))
  }
  /// `user` no longer plays: the session is deactivated if nobody else holds it.
  static func release(_ user: AnyObject) {
    let id = ObjectIdentifier(user)
    queue.async {
      guard users.remove(id) != nil, users.isEmpty else { return }
      try? AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation)
    }
  }
}

/// Plays the current item of its window, alone, without the system's
/// controls: no Now Playing, no remote commands, the lock screen keeps
/// playback's track. Its position is counted by Rust, which never asks; it
/// tells Rust when it stops by itself (an interruption, headphones gone, a
/// failure) and closes when the system's media services reset.
final class PreviewPlayer: HostedPlayer {
  private let player = AVPlayer()
  private let emit: (NativePlayerEvent) -> Void
  private var record: WindowItem?
  private var generation: UInt64 = 0
  private var notifications: [NSObjectProtocol] = []
  private var observations: [NSKeyValueObservation] = []
  private var itemStatus: NSKeyValueObservation?
  /// Rust asked it to play: a stop it did not ask for is told.
  private var desired = false
  private var activation: UInt64 = 0
  private var released = false

  init(emit: @escaping (NativePlayerEvent) -> Void) {
    self.emit = emit
    player.automaticallyWaitsToMinimizeStalling = false
    player.actionAtItemEnd = .pause
    observations.append(player.observe(\.status, options: [.new]) { [weak self] player, _ in
      guard player.status == .failed else { return }
      DispatchQueue.main.async { self?.close() }
    })
    let center = NotificationCenter.default
    notifications.append(center.addObserver(forName: .AVPlayerItemDidPlayToEndTime, object: nil, queue: .main) { [weak self] note in
      guard let self, let item = note.object as? AVPlayerItem, item === self.player.currentItem, let record = self.record else { return }
      self.desired = false
      self.emit(.ended(id: record.id, generation: self.generation))
    })
    notifications.append(center.addObserver(forName: .AVPlayerItemFailedToPlayToEndTime, object: nil, queue: .main) { [weak self] note in
      guard let self, let item = note.object as? AVPlayerItem else { return }
      self.fail(item, (note.userInfo?[AVPlayerItemFailedToPlayToEndTimeErrorKey] as? Error)?.localizedDescription)
    })
    notifications.append(center.addObserver(forName: AVAudioSession.interruptionNotification, object: nil, queue: .main) { [weak self] note in
      guard let raw = note.userInfo?[AVAudioSessionInterruptionTypeKey] as? UInt,
            AVAudioSession.InterruptionType(rawValue: raw) == .began else { return }
      // iOS has paused it already: Rust is told, the preview does not resume.
      self?.stopped()
    })
    notifications.append(center.addObserver(forName: AVAudioSession.routeChangeNotification, object: nil, queue: .main) { [weak self] note in
      guard let reason = note.userInfo?[AVAudioSessionRouteChangeReasonKey] as? UInt,
            reason == AVAudioSession.RouteChangeReason.oldDeviceUnavailable.rawValue else { return }
      self?.stopped()
    })
    notifications.append(center.addObserver(forName: AVAudioSession.mediaServicesWereResetNotification, object: nil, queue: .main) { [weak self] _ in
      self?.close()
    })
  }
  /// It stopped by itself while it was to play: paused, and Rust told.
  private func stopped() {
    guard desired else { return }
    pause(); emit(.command(command: .pause))
  }
  /// `item` failed: told if it is still the one loaded.
  private func fail(_ item: AVPlayerItem, _ reason: String?) {
    guard !released, item === player.currentItem, let record else { return }
    desired = false; player.pause()
    emit(.failed(id: record.id, generation: generation, reason: reason ?? "Unable to play audio file"))
  }
  /// Broken for good: Rust makes another on the next preview.
  private func close() {
    guard !released else { return }
    release(); emit(.closed)
  }
  func setWindow(_ window: PlayerWindow) {
    guard !released else { return }
    emit(.window(seq: window.seq, applied: true))
    generation = window.generation
    guard let index = Int(exactly: window.current), window.items.indices.contains(index) else {
      stop(); return
    }
    let next = window.items[index]
    record = next
    player.volume = next.gain
    let item = AVPlayerItem(url: URL(fileURLWithPath: next.path))
    itemStatus = item.observe(\.status, options: [.new]) { [weak self] item, _ in
      guard item.status == .failed else { return }
      DispatchQueue.main.async { self?.fail(item, item.error?.localizedDescription) }
    }
    player.replaceCurrentItem(with: item)
  }
  func play() {
    guard !released else { return }
    desired = true
    activation &+= 1
    let request = activation
    AudioSession.queue.async { [weak self] in
      guard let self else { return }
      let error: Error?
      do { try AudioSession.acquire(self); error = nil } catch let cause { error = cause }
      DispatchQueue.main.async {
        guard !self.released, self.desired, self.activation == request else { return }
        if let error {
          NSLog("[tape-player] preview audio session: %@", error.localizedDescription)
          self.desired = false; self.emit(.command(command: .pause)); return
        }
        self.player.play()
        if let record = self.record { self.emit(.started(id: record.id, generation: self.generation)) }
      }
    }
  }
  func pause() { desired = false; activation &+= 1; player.pause() }
  func seek(_ ms: UInt64) {
    player.seek(to: CMTime(seconds: Double(ms) / 1000, preferredTimescale: 1000), toleranceBefore: .zero, toleranceAfter: .zero)
  }
  func stop() {
    pause(); player.replaceCurrentItem(with: nil); record = nil; itemStatus = nil
    AudioSession.release(self)
  }
  func release() {
    guard !released else { return }
    stop(); released = true
    observations.removeAll()
    notifications.forEach(NotificationCenter.default.removeObserver)
    notifications.removeAll()
  }
}

// DIAG: temporary, removed after the AirPlay investigation.
func diag(_ message: String) {
  let route = AVAudioSession.sharedInstance().currentRoute.outputs.map { "\($0.portType.rawValue):\($0.portName)" }.joined(separator: ",")
  FileHandle.standardError.write("[tape-diag] \(message) | route=\(route)\n".data(using: .utf8)!)
}

/// Each AVPlayerItem is an occurrence, not a track. Refills keep the current
/// item and its decoder; only the future portion of AVQueuePlayer is edited.
final class TapePlayer: HostedPlayer {
  let player = AVQueuePlayer()
  private let emit: (NativePlayerEvent) -> Void
  private let snapshot: (UInt64) -> Void
  private var generation: UInt64 = 0
  private var records: [ObjectIdentifier: WindowItem] = [:]
  private var observations: [NSKeyValueObservation] = []
  private var itemObservations: [ObjectIdentifier: NSKeyValueObservation] = [:]
  private var notifications: [NSObjectProtocol] = []
  private var tick: Any?
  private var activation: UInt64 = 0
  private var sessionReady = false
  private(set) var desired = false
  private var interrupted = false
  private var editing = false
  private(set) var released = false
  private var announced: UInt64?
  private var ended: UInt64?
  private var last: WindowItem?
  private var failures: [ObjectIdentifier: String] = [:]
  private var artwork: MPMediaItemArtwork?
  private var artworkID: UInt64?

  init(emit: @escaping (NativePlayerEvent) -> Void, snapshot: @escaping (UInt64) -> Void) {
    self.emit = emit; self.snapshot = snapshot
    player.automaticallyWaitsToMinimizeStalling = false
    diag("init allowsExternalPlayback=\(player.allowsExternalPlayback)")
    observations.append(player.observe(\.isExternalPlaybackActive, options: [.new]) { player, _ in
      diag("externalPlaybackActive=\(player.isExternalPlaybackActive)")
    })
    observations.append(player.observe(\.currentItem, options: [.new]) { [weak self] _, _ in self?.scheduleReconcile() })
    observations.append(player.observe(\.status, options: [.new]) { [weak self] player, _ in
      diag("player.status=\(player.status.rawValue) error=\(String(describing: player.error))")
      if player.status == .failed { DispatchQueue.main.async { self?.release() } }
    })
    observations.append(player.observe(\.timeControlStatus, options: [.new]) { [weak self] player, _ in
      diag("timeControlStatus=\(player.timeControlStatus.rawValue) waiting=\(player.reasonForWaitingToPlay?.rawValue ?? "-") t=\(player.currentTime().seconds)")
      self?.scheduleReconcile()
    })
    tick = player.addPeriodicTimeObserver(forInterval: CMTime(seconds: 0.1, preferredTimescale: 1000), queue: .main) { [weak self] _ in
      self?.reconcile()
    }
    let center = NotificationCenter.default
    notifications.append(center.addObserver(forName: .AVPlayerItemFailedToPlayToEndTime, object: nil, queue: .main) { [weak self] note in
      diag("failedToPlayToEnd current=\((note.object as AnyObject) === self?.player.currentItem) error=\(String(describing: note.userInfo?[AVPlayerItemFailedToPlayToEndTimeErrorKey]))")
      guard let self, let item = note.object as? AVPlayerItem, self.player.currentItem === item else { return }
      self.failures[ObjectIdentifier(item)] = (note.userInfo?[AVPlayerItemFailedToPlayToEndTimeErrorKey] as? Error)?.localizedDescription ?? "Audio decoding failed"
      self.reconcile()
    })
    notifications.append(center.addObserver(forName: .AVPlayerItemDidPlayToEndTime, object: nil, queue: .main) { [weak self] note in
      if let item = note.object as? AVPlayerItem { diag("didPlayToEnd t=\(item.currentTime().seconds) duration=\(item.duration.seconds) current=\(item === self?.player.currentItem) items=\(self?.player.items().count ?? -1)") }
      guard let self, let item = note.object as? AVPlayerItem, let record = self.records[ObjectIdentifier(item)] else { return }
      // Only the last item ends the window. Intermediate transitions are owned
      // by AVQueuePlayer and announce Started when audio actually begins.
      if self.player.items().count <= 1 && (self.player.currentItem === item || self.player.currentItem == nil) {
        self.finish(record)
      }
    })
    notifications.append(center.addObserver(forName: AVAudioSession.interruptionNotification, object: nil, queue: .main) { [weak self] note in
      self?.interruption(note)
    })
    notifications.append(center.addObserver(forName: AVAudioSession.routeChangeNotification, object: nil, queue: .main) { [weak self] note in
      diag("routeChange reason=\(note.userInfo?[AVAudioSessionRouteChangeReasonKey] ?? "-") previous=\((note.userInfo?[AVAudioSessionRouteChangePreviousRouteKey] as? AVAudioSessionRouteDescription)?.outputs.map { $0.portName } ?? [])")
      guard let self, let reason = note.userInfo?[AVAudioSessionRouteChangeReasonKey] as? UInt,
            reason == AVAudioSession.RouteChangeReason.oldDeviceUnavailable.rawValue else { return }
      self.pause(); self.emit(.command(command: .pause))
    })
    notifications.append(center.addObserver(forName: AVAudioSession.mediaServicesWereResetNotification, object: nil, queue: .main) { [weak self] _ in
      diag("mediaServicesWereReset")
      // Close the broken native session. Rust can create another on next Play.
      self?.release()
    })
  }
  private var current: WindowItem? {
    player.currentItem.flatMap { records[ObjectIdentifier($0)] }
  }
  private func scheduleReconcile() {
    DispatchQueue.main.async { [weak self] in self?.reconcile() }
  }
  private func makeItem(_ record: WindowItem) -> AVPlayerItem {
    // URL(fileURLWithPath:) cannot create a remote/network asset.
    let item = AVPlayerItem(url: URL(fileURLWithPath: record.path))
    records[ObjectIdentifier(item)] = record
    itemObservations[ObjectIdentifier(item)] = item.observe(\.status, options: [.new]) { [weak self] item, _ in
      diag("item.status=\(item.status.rawValue) error=\(String(describing: item.error)) \(record.title)")
      self?.scheduleReconcile()
    }
    return item
  }
  func setWindow(_ window: PlayerWindow) {
    guard !released else { return }
    if let condition = window.ifPlaying, condition != (current ?? last)?.id {
      emit(.window(seq: window.seq, applied: false)); return
    }
    diag("setWindow current=\(window.current) items=\(window.items.map { $0.title })")
    generation = window.generation
    editing = true
    let oldItems = player.items()
    let oldRecords = records
    let selected = Int(exactly: window.current)
    let tail = selected.flatMap { window.items.indices.contains($0) ? Array(window.items[$0...]) : nil } ?? []
    let keepCurrent = current?.id == tail.first?.id && player.currentItem != nil
    var retained: [UInt64: AVPlayerItem] = [:]
    for item in oldItems {
      if let record = oldRecords[ObjectIdentifier(item)] { retained[record.id] = item }
    }
    if !keepCurrent {
      if let old = current { retained.removeValue(forKey: old.id) }
      announced = nil; ended = nil
      if let id = tail.first?.id, oldItems.contains(where: { oldRecords[ObjectIdentifier($0)]?.id == id }) {
        while let item = player.currentItem, oldRecords[ObjectIdentifier(item)]?.id != id { player.advanceToNextItem() }
      } else {
        player.removeAllItems()
      }
    }
    // Keep the longest matching prefix, including prepared future items.
    let queued = player.items()
    var prefix = 0
    while prefix < queued.count && prefix < tail.count && records[ObjectIdentifier(queued[prefix])]?.id == tail[prefix].id {
      // A kept item takes the window's record: its gain may have changed.
      records[ObjectIdentifier(queued[prefix])] = tail[prefix]
      prefix += 1
    }
    for item in queued.dropFirst(prefix) { player.remove(item) }
    var after = player.items().last
    for record in tail.dropFirst(prefix) {
      var item = retained[record.id] ?? makeItem(record)
      if !player.canInsert(item, after: after) { item = makeItem(record) }
      records[ObjectIdentifier(item)] = record
      player.insert(item, after: after); after = item
    }
    let active = Set(player.items().map(ObjectIdentifier.init))
    records = records.filter { active.contains($0.key) }
    itemObservations = itemObservations.filter { active.contains($0.key) }
    failures = failures.filter { active.contains($0.key) }
    last = current
    player.actionAtItemEnd = player.items().count > 1 ? .advance : .pause
    editing = false
    // The new item's gain before it is heard.
    if let gain = current?.gain, player.volume != gain { player.volume = gain }
    // Replacing a queue may reset rate. Preserve intent, including suppression.
    resumeIfAllowed()
    // Update the position snapshot before acknowledging the window, and
    // acknowledge before reconcile can emit Started, Failed or Ended for it.
    publish()
    emit(.window(seq: window.seq, applied: true))
    reconcile()
  }
  func play() {
    guard !released else { return }
    desired = true
    if ended != nil { ended = nil; announced = nil; player.seek(to: .zero) }
    // An explicit Play takes the audio back: some interruptions never end,
    // as an AirPlay speaker gone. If iOS refuses, activation fails and pauses.
    if interrupted { interrupted = false; emit(.interrupted(interrupted: false)) }
    if sessionReady { resumeIfAllowed(); reconcile(); return }
    activation &+= 1
    let request = activation
    AudioSession.queue.async { [weak self] in
      guard let self else { return }
      let error: Error?
      do { try AudioSession.acquire(self); error = nil } catch let cause { error = cause }
      DispatchQueue.main.async {
        guard !self.released, self.activation == request else { return }
        if let error {
          self.desired = false; self.player.pause()
          self.emit(.command(command: .pause))
          NSLog("[tape-player] audio session: %@", error.localizedDescription)
        } else {
          self.sessionReady = true
          self.resumeIfAllowed(); self.reconcile()
        }
      }
    }
  }
  private func resumeIfAllowed() { if desired && sessionReady && !interrupted && ended == nil { player.play() } }
  /// A user Pause ends an interruption: it will not resume by itself.
  func pause() {
    desired = false; activation &+= 1; player.pause()
    if interrupted { interrupted = false; emit(.interrupted(interrupted: false)) }
    publish()
  }
  func seek(_ ms: UInt64) {
    ended = nil
    let duration = player.currentItem?.duration.seconds ?? .nan
    let seconds = min(Double(ms) / 1000, duration.isFinite ? max(0, duration) : Double(Int64.max) / 1000)
    player.seek(to: CMTime(seconds: seconds, preferredTimescale: 1000), toleranceBefore: .zero, toleranceAfter: .zero) { [weak self] _ in
      DispatchQueue.main.async { self?.resumeIfAllowed(); self?.publish() }
    }
  }
  func stop() {
    desired = false; activation &+= 1; sessionReady = false; player.pause(); player.removeAllItems()
    records.removeAll(); itemObservations.removeAll(); failures.removeAll(); announced = nil; ended = nil; last = nil
    if interrupted { interrupted = false; emit(.interrupted(interrupted: false)) }
    snapshot(0); MPNowPlayingInfoCenter.default().nowPlayingInfo = nil
    AudioSession.release(self)
  }
  private func reconcile() {
    guard !released && !editing else { return }
    while let item = player.currentItem, let record = current, desired && ended != record.id && (item.status == .failed || failures[ObjectIdentifier(item)] != nil) {
      diag("reconcile: emit failed for \(record.title)")
      emit(.failed(id: record.id, generation: generation, reason: failures[ObjectIdentifier(item)] ?? item.error?.localizedDescription ?? "Unable to play audio file"))
      if player.items().count > 1 { player.advanceToNextItem(); announced = nil; resumeIfAllowed() }
      else { finish(record); break }
    }
    if let record = current {
      last = record
      if player.volume != record.gain { player.volume = record.gain }
      player.actionAtItemEnd = player.items().count > 1 ? .advance : .pause
      if player.timeControlStatus == .playing && player.currentItem?.status == .readyToPlay && failures[ObjectIdentifier(player.currentItem!)] == nil && ended == nil && announced != record.id {
        announced = record.id; ended = nil
        emit(.started(id: record.id, generation: generation))
      }
    }
    publish()
  }
  private func finish(_ record: WindowItem) {
    guard !released && !editing && ended != record.id else { return }
    diag("finish \(record.title)")
    ended = record.id; player.pause()
    emit(.ended(id: record.id, generation: generation)); publish()
  }
  private func interruption(_ note: Notification) {
    diag("interruption \(note.userInfo ?? [:])")
    guard let raw = note.userInfo?[AVAudioSessionInterruptionTypeKey] as? UInt,
          let type = AVAudioSession.InterruptionType(rawValue: raw) else { return }
    if type == .began {
      if desired && !interrupted { activation &+= 1; sessionReady = false; interrupted = true; player.pause(); emit(.interrupted(interrupted: true)) }
    } else {
      let options = AVAudioSession.InterruptionOptions(rawValue: note.userInfo?[AVAudioSessionInterruptionOptionKey] as? UInt ?? 0)
      if interrupted && !options.contains(.shouldResume) { pause(); emit(.command(command: .pause)) }
      if interrupted { interrupted = false; emit(.interrupted(interrupted: false)) }
      if desired { play() }
    }
    publish()
  }
  private func publish() {
    let seconds = player.currentTime().seconds
    let ms = seconds.isFinite && seconds > 0 ? UInt64(min(seconds * 1000, Double(Int64.max))) : 0
    snapshot(ms)
    guard let record = current ?? last else { return }
    var info: [String: Any] = [MPMediaItemPropertyTitle: record.title,
      MPMediaItemPropertyArtist: record.artist, MPNowPlayingInfoPropertyElapsedPlaybackTime: Double(ms) / 1000,
      MPNowPlayingInfoPropertyPlaybackRate: player.timeControlStatus == .playing ? 1.0 : 0.0]
    if let album = record.album { info[MPMediaItemPropertyAlbumTitle] = album }
    let duration = player.currentItem?.duration.seconds ?? .nan
    if duration.isFinite { info[MPMediaItemPropertyPlaybackDuration] = duration }
    else if let ms = record.durationMs { info[MPMediaItemPropertyPlaybackDuration] = Double(ms) / 1000 }
    if artworkID != record.id {
      artworkID = record.id; artwork = nil
      if let path = record.cover {
        DispatchQueue.global(qos: .utility).async { [weak self] in
          guard let image = UIImage(contentsOfFile: path) else { return }
          DispatchQueue.main.async {
            guard let self, !self.released, self.artworkID == record.id else { return }
            self.artwork = MPMediaItemArtwork(boundsSize: image.size) { _ in image }
            self.publish()
          }
        }
      }
    }
    if let artwork { info[MPMediaItemPropertyArtwork] = artwork }
    MPNowPlayingInfoCenter.default().nowPlayingInfo = info
  }
  func handleRemoteCommand(_ command: PlayerCommand) {
    guard !released else { return }
    emit(.command(command: command))
  }
  func handleRemoteSeek(_ ms: UInt64) {
    guard !released, let id = (current ?? last)?.id else { return }
    emit(.command(command: .seek(id: id, generation: generation, ms: ms)))
  }
  func release() {
    diag("release")
    guard !released else { return }
    stop(); released = true
    if let tick { player.removeTimeObserver(tick) }
    tick = nil; observations.removeAll()
    for observer in notifications { NotificationCenter.default.removeObserver(observer) }
    notifications.removeAll()
    emit(.closed)
  }
}
