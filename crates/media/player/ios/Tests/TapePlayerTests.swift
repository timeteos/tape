import AVFoundation
import XCTest

@MainActor
final class TapePlayerTests: XCTestCase {
  private var engine: TapePlayer!
  private var events: [NativePlayerEvent] = []
  private var lastSnapshot: UInt64 = 0
  private var snapshotAtWindowAck: [UInt64: UInt64] = [:]
  private var directory: URL!
  override func setUp() async throws {
    directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
    try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
    events = []
    lastSnapshot = 0
    snapshotAtWindowAck = [:]
    engine = TapePlayer(
      emit: { event in
        if case let .window(seq, true) = event {
          self.snapshotAtWindowAck[seq] = self.lastSnapshot
        }
        self.events.append(event)
      },
      snapshot: { self.lastSnapshot = $0 }
    )
  }
  override func tearDown() async throws {
    engine.release(); engine = nil
    try FileManager.default.removeItem(at: directory)
  }
  private func item(_ id: UInt64, broken: Bool = false, seconds: Double = 0.6) throws -> WindowItem {
    let url = directory.appendingPathComponent("\(id).wav")
    var data = Data()
    if !broken {
      let count = UInt32(seconds * 8000) * 2
      func word<T: FixedWidthInteger>(_ value: T) { var le = value.littleEndian; withUnsafeBytes(of: &le) { data.append(contentsOf: $0) } }
      data.append(contentsOf: "RIFF".utf8); word(count + 36); data.append(contentsOf: "WAVEfmt ".utf8)
      word(UInt32(16)); word(UInt16(1)); word(UInt16(1)); word(UInt32(8000)); word(UInt32(16000)); word(UInt16(2)); word(UInt16(16))
      data.append(contentsOf: "data".utf8); word(count); data.append(Data(count: Int(count)))
    } else { data = Data("broken audio".utf8) }
    try data.write(to: url)
    return WindowItem(id: id, path: url.path, title: "Track \(id)", artist: "Tape", album: nil, cover: nil, durationMs: UInt64(seconds * 1000), gain: 1)
  }
  private func window(_ items: [WindowItem], seq: UInt64 = 1, generation: UInt64 = 1, condition: UInt64? = nil, current: UInt64 = 0) {
    engine.setWindow(PlayerWindow(seq: seq, generation: generation, ifPlaying: condition, current: current, items: items))
  }
  private func until(_ condition: () -> Bool, file: StaticString = #filePath, line: UInt = #line) async throws {
    let deadline = Date().addingTimeInterval(8)
    while !condition() && Date() < deadline { try await Task.sleep(nanoseconds: 20_000_000) }
    XCTAssertTrue(condition(), "Timed out, events: \(events)", file: file, line: line)
  }
  func testNaturalTransitionsAndFinalEnd() async throws {
    window([try item(1), try item(2)])
    engine.play()
    try await until { self.events.contains(.ended(id: 2, generation: 1)) }
    XCTAssertEqual(events, [.window(seq: 1, applied: true), .started(id: 1, generation: 1), .started(id: 2, generation: 1), .ended(id: 2, generation: 1)])
    XCTAssertNotNil(engine.player.currentItem)
  }
  func testRefillsKeepCurrentAndPreparedTailRejectStaleGeneration() async throws {
    let a = try item(1, seconds: 3), b = try item(2)
    window([a, b]); engine.play()
    try await until { self.events.contains(.started(id: 1, generation: 1)) }
    let current = engine.player.currentItem
    let next = engine.player.items().last
    window([a, b, try item(3)], seq: 2, generation: 1, condition: 1)
    XCTAssertTrue(engine.player.currentItem === current)
    XCTAssertTrue(engine.player.items()[1] === next)
    window([b], seq: 3, generation: 99, condition: 99)
    XCTAssertEqual(events.last, .window(seq: 3, applied: false))
    engine.player.advanceToNextItem()
    try await until { self.events.contains(.started(id: 2, generation: 1)) }
  }
  func testPausedFailureWaitsForPlayAndOnlyReportsOnce() async throws {
    window([try item(1, broken: true)])
    try await Task.sleep(nanoseconds: 300_000_000)
    XCTAssertEqual(events, [.window(seq: 1, applied: true)])
    engine.play()
    try await until { self.events.contains(.ended(id: 1, generation: 1)) }
    try await Task.sleep(nanoseconds: 300_000_000)
    XCTAssertEqual(events.filter { if case .failed = $0 { return true }; return false }.count, 1)
  }
  func testBrokenItemSkipsToNextAndStaleEndIsIgnored() async throws {
    window([try item(1, broken: true), try item(2, seconds: 3)])
    engine.play()
    try await until { self.events.contains(.started(id: 2, generation: 1)) }
    let old = engine.player.currentItem!
    window([try item(3, seconds: 3)], seq: 2, generation: 2)
    NotificationCenter.default.post(name: .AVPlayerItemDidPlayToEndTime, object: old)
    try await until { self.events.contains(.started(id: 3, generation: 2)) }
    XCTAssertFalse(events.contains(.ended(id: 2, generation: 2)))
  }
  func testPreviousDoesNotReusePartlyPlayedItemAsFutureTrack() async throws {
    let previous = try item(1), current = try item(2, seconds: 3)
    window([current]); engine.play()
    try await until { self.events.contains(.started(id: 2, generation: 1)) }
    engine.seek(1500)
    try await until { self.engine.player.currentTime().seconds > 1 }
    let old = engine.player.currentItem
    window([previous, current], seq: 2, generation: 2)
    XCTAssertFalse(engine.player.items().last === old)
    XCTAssertEqual(engine.player.items().last!.currentTime().seconds, 0)
  }
  func testInterruptionReplacementPauseAndRelease() async throws {
    window([try item(1, seconds: 3)]); engine.play()
    try await until { self.events.contains(.started(id: 1, generation: 1)) }
    let center = NotificationCenter.default
    center.post(name: AVAudioSession.interruptionNotification, object: nil, userInfo: [AVAudioSessionInterruptionTypeKey: AVAudioSession.InterruptionType.began.rawValue])
    XCTAssertEqual(events.last, .interrupted(interrupted: true))
    window([try item(2, seconds: 3)], seq: 2, generation: 2)
    XCTAssertEqual(engine.player.rate, 0)
    engine.pause()
    center.post(name: AVAudioSession.interruptionNotification, object: nil, userInfo: [AVAudioSessionInterruptionTypeKey: AVAudioSession.InterruptionType.ended.rawValue, AVAudioSessionInterruptionOptionKey: AVAudioSession.InterruptionOptions.shouldResume.rawValue])
    XCTAssertEqual(engine.player.rate, 0)
    XCTAssertEqual(events.last, .interrupted(interrupted: false))
    engine.release()
    XCTAssertEqual(events.last, .closed)
  }
  func testPausedSkipResetsPositionSnapshotBeforeWindowAck() async throws {
    let a = try item(1, seconds: 3), b = try item(2, seconds: 3)
    window([a, b]); engine.play()
    try await until { self.events.contains(.started(id: 1, generation: 1)) }
    engine.seek(1500)
    try await until { self.lastSnapshot >= 1400 }
    engine.pause()
    XCTAssertGreaterThanOrEqual(lastSnapshot, 1400)
    window([b], seq: 2, generation: 2)
    XCTAssertEqual(snapshotAtWindowAck[2], 0)
    XCTAssertEqual(lastSnapshot, 0)
  }
}
