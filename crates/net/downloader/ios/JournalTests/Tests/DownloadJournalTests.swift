import Foundation
import XCTest
@testable import DownloadJournal

final class DownloadJournalTests: XCTestCase {
  // Deterministic executor: callbacks, disk failures and time are under test control.
  // The production host executes exactly these effects on its serial control queue.
  final class Harness {
    var state = DownloadJournal()
    var disk: Data?
    var failSave = false
    var moveError: String?
    var receiver = true
    var outcomes: [DownloadJournal.Entry] = []
    var tasks: Set<String> = []
    var resumed: Set<String> = []
    var cancelled: [String] = []
    var deleted: [String] = []
    var moves: [String] = []
    var failures: [String] = []
    func execute(_ effects: [DownloadJournal.Effect]) {
      for effect in effects {
        switch effect {
        case .create(let entry):
          tasks.insert(entry.attempt)
          execute(state.taskCreated(entry))
        case .resume(let attempt): resumed.insert(attempt)
        case .cancel(let attempt): cancelled.append(attempt); tasks.remove(attempt)
        case .delete(let path): deleted.append(path)
        case .move(let attempt, let temp, _):
          moves.append(temp)
          execute(state.moved(attempt, temporary: temp, error: moveError))
        case .persist(let data, let submitted):
          if failSave { execute(state.persistenceFailed(submitted, reason: "disk full")) }
          else { disk = data; execute(state.persisted(submitted)) }
        case .deliver(let entry):
          if receiver && state.needsDelivery(entry.attempt) {
            outcomes.append(entry); state.acknowledge(entry.attempt)
          }
        case .rejected(_, let reason): failures.append(reason)
        }
      }
    }
    @discardableResult func submit() -> String {
      execute(state.submit(id: "blob", destination: "/destination", size: 7, url: "https://peer/t/blob", silent: false))
      return state.entries.values.first(where: { $0.phase == .running })?.attempt ?? ""
    }
    func cancel() { execute(state.cancel(ids: ["blob"])) }
    func retry() { execute(state.retry()) }
  }
  func testCancelReturnsFailedWithoutAnyTaskCallback() {
    let h = Harness(); _ = h.submit(); h.cancel()
    XCTAssertEqual(h.outcomes.map(\.reason), ["cancelled"])
    XCTAssertEqual(h.outcomes.first?.success, false)
    XCTAssertEqual(h.deleted, ["/destination"])
    XCTAssertEqual(h.cancelled.count, 1)
  }
  func testLateFinishAfterCancelOnlyDiscardsTemporaryFile() {
    let h = Harness(); let old = h.submit(); h.cancel()
    let new = h.submit()
    h.execute(h.state.finish(old, temporary: "/late", error: nil))
    h.execute(h.state.complete(old, error: "late error"))
    XCTAssertEqual(h.deleted.last, "/late")
    XCTAssertTrue(h.moves.isEmpty)
    XCTAssertEqual(h.state.entries[new]?.phase, .running)
    XCTAssertEqual(h.outcomes.count, 1)
  }
  func testCancelPersistenceFailureDeliversOnceAndRetries() throws {
    let h = Harness(); _ = h.submit(); h.failSave = true; h.cancel()
    for _ in 0..<3 { h.retry() }
    XCTAssertEqual(h.outcomes.map(\.reason), ["cancelled"])
    h.failSave = false; h.retry()
    XCTAssertTrue(try DownloadJournal.restore(h.disk!).entries.isEmpty)
  }
  func testUnavailableReceiverDoesNotBlockCancel() {
    let h = Harness(); _ = h.submit(); h.receiver = false; h.cancel()
    XCTAssertEqual(h.state.entries.values.first?.reason, "cancelled")
    XCTAssertTrue(h.outcomes.isEmpty)
    h.receiver = true; h.retry()
    XCTAssertEqual(h.outcomes.count, 1)
  }
  func testKillBeforePersistLeavesNoRunningEntry() {
    let h = Harness()
    guard case .create(let entry) = h.state.submit(id: "blob", destination: "/destination",
      size: 7, url: "https://peer/t/blob", silent: false).first! else { return XCTFail("create expected") }
    _ = h.state.taskCreated(entry) // suspended task tagged, persistence not executed
    XCTAssertTrue(h.state.entries.isEmpty)
    XCTAssertNil(h.disk)
    XCTAssertTrue(h.resumed.isEmpty)
  }
  func testRelaunchCancelsUntrackedSessionTask() {
    let h = Harness(); let unknown = UUID().uuidString
    h.execute(h.state.reconcile([unknown], now: 0))
    XCTAssertEqual(h.cancelled, [unknown])
    XCTAssertTrue(h.resumed.isEmpty)
    XCTAssertNil(h.state.active([nil]))
  }
  func testMissingRunningTaskIsUnknownUntilGraceExpires() throws {
    let h = Harness(); let attempt = h.submit()
    h.state = try DownloadJournal.restore(h.disk!)
    h.execute(h.state.reconcile([], now: 100))
    XCTAssertNil(h.state.active([]))
    h.execute(h.state.tick(now: 109.99))
    XCTAssertTrue(h.outcomes.isEmpty)
    h.execute(h.state.tick(now: 110))
    XCTAssertEqual(h.outcomes.map(\.reason), ["interrupted"])
    XCTAssertEqual(h.outcomes.first?.attempt, attempt)
    XCTAssertEqual(h.state.active([]), [])
  }
  func testQueuedRealCompletionWinsDuringGrace() throws {
    let h = Harness(); let attempt = h.submit()
    h.state = try DownloadJournal.restore(h.disk!)
    h.execute(h.state.reconcile([], now: 0))
    h.execute(h.state.finish(attempt, temporary: "/download", error: nil))
    h.execute(h.state.tick(now: 10))
    XCTAssertEqual(h.outcomes.count, 1)
    XCTAssertEqual(h.outcomes.first?.success, true)
    XCTAssertEqual(h.moves, ["/download"])
  }
  func testReplacementAfterDeliveryWithFailedAcknowledgementSave() throws {
    let h = Harness(); let old = h.submit()
    h.execute(h.state.complete(old, error: "offline"))
    h.failSave = true; h.retry()
    XCTAssertNotNil(h.state.entries[old])
    h.failSave = false
    let new = h.submit()
    XCTAssertNotEqual(old, new)
    let restored = try DownloadJournal.restore(h.disk!)
    XCTAssertNil(restored.entries[old])
    XCTAssertEqual(restored.entries[new]?.phase, .running)
  }
  func testSubmitPersistFailureReturnsPerJobFailureAndCancelsSuspendedTask() {
    let h = Harness(); h.failSave = true; _ = h.submit()
    XCTAssertEqual(h.failures, ["disk full"])
    XCTAssertEqual(h.cancelled.count, 1)
    XCTAssertTrue(h.resumed.isEmpty)
    XCTAssertTrue(h.state.entries.isEmpty)
    h.retry()
    XCTAssertTrue(h.outcomes.isEmpty)
  }
  func testFailedReplacementPreservesPreviousTerminalEntry() {
    let h = Harness(); let old = h.submit()
    h.execute(h.state.complete(old, error: "offline"))
    h.failSave = true; _ = h.submit()
    XCTAssertEqual(h.failures, ["disk full"])
    XCTAssertEqual(h.state.entries[old]?.phase, .terminal)
  }
  func testDuplicateRunningSubmitIsExplicitlyRejected() {
    let h = Harness(); _ = h.submit(); _ = h.submit()
    XCTAssertEqual(h.failures, ["Download already running"])
    XCTAssertEqual(h.resumed.count, 1)
  }
  func testOutcomeReplaysAfterCrashBeforeAcknowledgementSave() throws {
    let h = Harness(); let attempt = h.submit()
    h.execute(h.state.complete(attempt, error: "offline"))
    h.state = try DownloadJournal.restore(h.disk!)
    h.retry()
    XCTAssertEqual(h.outcomes.map(\.reason), ["offline", "offline"])
  }
  func testOldAndUnreadableJournalsAreRejected() {
    for text in ["{}", "{\"version\":2,\"entries\":{}}", "{\"version\":3,\"entries\":{}}", "garbage"] {
      XCTAssertThrowsError(try DownloadJournal.restore(Data(text.utf8)))
    }
  }
  func testSilentFlagPersistsAcrossRestore() throws {
    let h = Harness()
    h.execute(h.state.submit(id: "cover", destination: "/cover", size: 7, url: "https://peer/t/cover", silent: true))
    let restored = try DownloadJournal.restore(h.disk!)
    XCTAssertEqual(restored.entries.values.first?.silent, true)
  }
  func testResponseValidationDiscardsInvalidFilesWithoutMoving() {
    for (status, response, bytes, reason) in [
      (500, "https://peer/t/blob", 7, "Download HTTP error"),
      (200, "https://other/t/blob", 7, "Download redirected"),
      (200, "https://peer/t/blob", 8, "Download size mismatch")
    ] {
      let h = Harness(); let attempt = h.submit()
      h.execute(h.state.received(attempt, temporary: "/temp", status: status,
        response: URL(string: response), bytes: bytes, fileError: nil))
      XCTAssertEqual(h.outcomes.map(\.reason), [reason])
      XCTAssertTrue(h.moves.isEmpty)
      XCTAssertEqual(h.deleted, ["/temp", "/destination"])
    }
  }
  func testMoveFailureDeletesTemporaryAndDestinationBeforeDelivery() {
    let h = Harness(); let attempt = h.submit(); h.moveError = "move failed"
    h.execute(h.state.finish(attempt, temporary: "/temp", error: nil))
    XCTAssertEqual(h.deleted, ["/temp", "/destination"])
    XCTAssertEqual(h.outcomes.map(\.reason), ["move failed"])
  }
  func testOversizedProgressCancelsAndFailsOnce() {
    let h = Harness(); let attempt = h.submit()
    h.execute(h.state.progress(attempt, bytes: 8))
    h.execute(h.state.complete(attempt, error: "cancelled by OS"))
    XCTAssertEqual(h.cancelled, [attempt])
    XCTAssertEqual(h.outcomes.map(\.reason), ["Download size mismatch"])
  }
  func testMultipleMissingTasksSettleOnceEach() {
    let h = Harness(); _ = h.submit()
    h.execute(h.state.submit(id: "second", destination: "/second", size: 7, url: "https://peer/t/second", silent: false))
    h.execute(h.state.reconcile([], now: 0))
    h.execute(h.state.tick(now: 10))
    h.retry()
    XCTAssertEqual(h.outcomes.count, 2)
    XCTAssertEqual(Set(h.outcomes.map(\.id)), ["blob", "second"])
  }
  func testForeignSessionCallsCompletionImmediately() {
    var count = 0
    DownloadJournal.routeBackground("foreign", own: "tape", completion: { count += 1 },
      handle: { _ in XCTFail("foreign session retained") })
    XCTAssertEqual(count, 1)
  }
  func testOwnSessionRetainsCompletion() {
    var completion: (() -> Void)?
    var count = 0
    DownloadJournal.routeBackground("tape", own: "tape", completion: { count += 1 }, handle: { completion = $0 })
    XCTAssertEqual(count, 0); completion?(); XCTAssertEqual(count, 1)
  }
  func testRedirectChecksSchemeHostPortAndPath() {
    let requested = "https://peer/t/blob"
    XCTAssertTrue(DownloadJournal.sameResource(requested, URL(string: "https://PEER:443/t/blob")))
    for response in ["http://peer/t/blob", "https://other/t/blob", "https://peer:444/t/blob", "https://peer/else"] {
      XCTAssertFalse(DownloadJournal.sameResource(requested, URL(string: response)))
    }
    XCTAssertFalse(DownloadJournal.sameResource(requested, nil))
  }
}
