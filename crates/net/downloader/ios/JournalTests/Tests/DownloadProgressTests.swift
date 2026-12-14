import Foundation
import XCTest
@testable import DownloadJournal

final class DownloadProgressTests: XCTestCase {
  func testOverlappingBatchesAndDuplicateCallbacks() throws {
    var progress = DownloadProgress()
    progress.register("a", size: 100)
    progress.register("b", size: 200)
    progress.progress("a", bytes: 80)
    progress.progress("a", bytes: 20)
    XCTAssertEqual(progress.bytes, 80)
    progress.complete("a", success: true)
    progress.complete("a", success: false)
    progress.register("c", size: 300)
    progress.progress("b", bytes: 900)
    progress.complete("b", success: false)
    XCTAssertEqual(progress.total, 3)
    XCTAssertEqual(progress.completed, 2)
    XCTAssertEqual(progress.running, 1)
    XCTAssertEqual(progress.failed, 1)
    XCTAssertEqual(progress.bytes, 300)
    XCTAssertEqual(progress.expected, 600)
    let restored = try JSONDecoder().decode(DownloadProgress.self, from: JSONEncoder().encode(progress))
    XCTAssertEqual(restored.completed, 2)
    XCTAssertEqual(restored.running, 1)
  }
  func testCancellationAndRestoredCompletionsDoNotBecomeFailuresOrNewBatches() throws {
    var progress = DownloadProgress()
    progress.register("a", size: 10)
    progress.cancel("a")
    progress.complete("unknown", success: true)
    XCTAssertEqual(progress.cancelled, 1)
    XCTAssertEqual(progress.failed, 0)
    XCTAssertEqual(progress.running, 0)
    progress.finishedAt = Date(); progress.completionNotified = true
    var restored = try JSONDecoder().decode(DownloadProgress.self, from: JSONEncoder().encode(progress))
    restored.register("a", size: 10)
    XCTAssertNotNil(restored.finishedAt)
    XCTAssertEqual(restored.completionNotified, true)
    restored.register("b", size: 20)
    XCTAssertEqual(restored.total, 1)
    XCTAssertEqual(restored.completionNotified, false)
  }
  func testNewSessionResetsFinishedAggregate() {
    var progress = DownloadProgress()
    progress.register("a", size: 10)
    progress.complete("a", success: true)
    progress.finishedAt = Date()
    progress.register("b", size: 20)
    XCTAssertEqual(progress.total, 1)
    XCTAssertEqual(progress.completed, 0)
    XCTAssertNil(progress.finishedAt)
  }
}
