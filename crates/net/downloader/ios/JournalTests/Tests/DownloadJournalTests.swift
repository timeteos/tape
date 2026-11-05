import Foundation
import XCTest
@testable import DownloadJournal

final class DownloadJournalTests: XCTestCase {
  enum DiskError: Error { case full }
  func job(_ journal: inout DownloadJournal) -> String {
    journal.insert(id: "blob", destination: "/tmp/blob", size: 7, url: "https://peer/t/blob")!
  }
  func testCancelImmediateResubmitIgnoresDelayedOldCallbacks() throws {
    var journal = DownloadJournal()
    let old = job(&journal)
    journal.created(old)
    journal.cancel(old)
    journal.downloaded(old, success: true, reason: "")
    var delivered: [DownloadJournal.Entry] = []
    XCTAssertTrue(try journal.flush(save: { _ in }, deliver: { delivered.append($0); return true }).isEmpty)
    XCTAssertNil(journal.insert(id: "blob", destination: "/tmp/blob", size: 7, url: "https://peer/t/blob"))
    journal.completed(old, error: "OS cancellation")
    XCTAssertEqual(try journal.flush(save: { _ in }, deliver: { delivered.append($0); return true }), [old])
    let new = job(&journal)
    journal.created(new)
    journal.completed(old, error: "late failure")
    journal.downloaded(old, success: false, reason: "late callback")
    XCTAssertEqual(delivered.count, 1)
    XCTAssertEqual(delivered.first?.reason, "cancelled")
    XCTAssertNil(journal.entries[new]?.success)
  }
  func testSaveFailureRetainsOutcomeAndRetriesBeforeDelivery() throws {
    var journal = DownloadJournal()
    let attempt = job(&journal)
    journal.completed(attempt, error: "network")
    var count = 0
    XCTAssertThrowsError(try journal.flush(save: { _ in throw DiskError.full }, deliver: { _ in count += 1; return true }))
    XCTAssertTrue(journal.dirty)
    XCTAssertEqual(count, 0)
    var persisted = Data()
    XCTAssertEqual(try journal.flush(save: { persisted = $0 }, deliver: { _ in count += 1; return true }), [attempt])
    XCTAssertEqual(count, 1)
    XCTAssertTrue(try JSONDecoder().decode(DownloadJournal.self, from: persisted).entries.isEmpty)
  }
  func testCancelAlwaysNormalizesReasonAndCompletesOnce() throws {
    for error in [nil, "The operation was cancelled", "connection lost"] as [String?] {
      var journal = DownloadJournal()
      let attempt = job(&journal)
      journal.cancel(attempt)
      journal.completed(attempt, error: error)
      journal.completed(attempt, error: "duplicate")
      var count = 0
      _ = try journal.flush(save: { _ in }, deliver: {
        count += 1; XCTAssertEqual($0.reason, "cancelled"); XCTAssertEqual($0.success, false); return true
      })
      _ = try journal.flush(save: { _ in }, deliver: { _ in count += 1; return true })
      XCTAssertEqual(count, 1)
    }
  }
  func testCancelOverridesSuccessStillAwaitingPersistence() throws {
    var journal = DownloadJournal()
    let attempt = job(&journal)
    journal.downloaded(attempt, success: true, reason: "")
    journal.completed(attempt, error: nil)
    XCTAssertThrowsError(try journal.flush(save: { _ in throw DiskError.full }, deliver: { _ in
      XCTFail("must persist before delivery"); return true
    }))
    journal.cancel(attempt)
    _ = try journal.flush(save: { _ in }, deliver: {
      XCTAssertEqual($0.success, false)
      XCTAssertEqual($0.reason, "cancelled")
      return true
    })
  }
  func testAttachFailsTaskNeverCreatedAndKeepsAmbiguousAttempt() throws {
    var journal = DownloadJournal()
    let attempt = job(&journal)
    journal.reconcile([])
    XCTAssertEqual(journal.entries[attempt]?.phase, .completed)
    XCTAssertEqual(journal.entries[attempt]?.reason, "Download task was never created")
    _ = try journal.flush(save: { _ in }, deliver: { _ in true })
    let ambiguous = job(&journal)
    journal.creating(ambiguous)
    journal.reconcile([])
    _ = try journal.flush(save: { _ in }, deliver: { _ in true })
    XCTAssertEqual(journal.entries[ambiguous]?.phase, .creating)
    XCTAssertNil(journal.active([]))
  }
  func testActiveUnknownForUntaggedUnparseableOrUnmatchedTask() throws {
    var journal = DownloadJournal()
    let attempt = job(&journal)
    journal.created(attempt)
    _ = try journal.flush(save: { _ in }, deliver: { _ in false })
    XCTAssertEqual(journal.active([attempt]), ["blob"])
    XCTAssertNil(journal.active([attempt, nil]))
    XCTAssertNil(journal.active([attempt, "blob"]))
    XCTAssertNil(journal.active([UUID().uuidString]))
    XCTAssertNil(journal.active([]))
  }
  func testForeignSessionCallsCompletionImmediately() {
    var completed = false
    DownloadJournal.routeBackground("foreign", own: "tape", completion: { completed = true },
      handle: { _ in XCTFail("foreign session must not be retained") })
    XCTAssertTrue(completed)
  }
  func testOwnSessionInstallsCompletion() {
    var completion: (() -> Void)?
    var count = 0
    DownloadJournal.routeBackground("tape", own: "tape", completion: { count += 1 }, handle: { completion = $0 })
    XCTAssertEqual(count, 0)
    completion?()
    XCTAssertEqual(count, 1)
  }
  func testOutcomeReplaysAcrossRelaunchUntilAck() throws {
    var journal = DownloadJournal()
    let attempt = job(&journal)
    journal.completed(attempt, error: "offline")
    var disk = Data()
    _ = try journal.flush(save: { disk = $0 }, deliver: { _ in false })
    journal = try JSONDecoder().decode(DownloadJournal.self, from: disk)
    XCTAssertEqual(journal.entries[attempt]?.reason, "offline")
    _ = try journal.flush(save: { disk = $0 }, deliver: { _ in false })
    XCTAssertNotNil(journal.entries[attempt])
    _ = try journal.flush(save: { disk = $0 }, deliver: { _ in true })
    XCTAssertTrue(try JSONDecoder().decode(DownloadJournal.self, from: disk).entries.isEmpty)
  }
  func testAckSaveFailureDoesNotReleaseAttempt() throws {
    var journal = DownloadJournal()
    let attempt = job(&journal)
    journal.completed(attempt, error: "cancelled")
    var writes = 0
    var deliveries = 0
    XCTAssertThrowsError(try journal.flush(save: { _ in
      writes += 1; if writes == 2 { throw DiskError.full }
    }, deliver: { _ in deliveries += 1; return true }))
    XCTAssertNotNil(journal.entries[attempt])
    XCTAssertEqual(try journal.flush(save: { _ in }, deliver: { _ in deliveries += 1; return true }), [attempt])
    XCTAssertEqual(deliveries, 1)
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
