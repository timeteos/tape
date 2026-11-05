import Foundation
import Security
import UserNotifications
import ExpoModulesCore
import UIKit

// All journal and destination mutations are serialized. Delegates use a separate
// queue so a synchronous Rust cancel can wait for the final completion callback.
public final class TapeDownloaderHost: NSObject, DownloaderHost, URLSessionDownloadDelegate, @unchecked Sendable {
  public static let shared = TapeDownloaderHost()
  public static let sessionID = "com.timo-obrecht.tape.downloads"
  public static func install() { installDownloaderHost(host: shared) }
  private let control = DispatchQueue(label: "tape.downloads.control")
  private var state = DownloadJournal()
  private var token: Int64?
  private var waiters: [String: [DispatchSemaphore]] = [:]
  private var backgroundCompletion: (() -> Void)?
  private var finishedBackgroundEvents = false
  private var journalError: Error?
  private let journal: URL
  private var session: URLSession!
  private var retry: DispatchSourceTimer?

  private override init() {
    let base = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
      .appendingPathComponent("tape/downloader")
    journal = base.appendingPathComponent("jobs.json")
    super.init()
    do {
      try FileManager.default.createDirectory(at: base, withIntermediateDirectories: true)
      if FileManager.default.fileExists(atPath: journal.path) {
        let data = try Data(contentsOf: journal)
        do { state = try JSONDecoder().decode(DownloadJournal.self, from: data) }
        catch {
          // Upgrade the first host's blob-keyed journal without dropping jobs.
          // Legacy active tasks have no attempt UUID: keep them unresolved.
          struct Legacy: Decodable {
            let id: String; let destination: String; let size: UInt64
            let outcome: Bool?; let reason: String; let cancelled: Bool?
          }
          let old = try JSONDecoder().decode([String: Legacy].self, from: data)
          for entry in old.values {
            let attempt = state.insert(id: entry.id, destination: entry.destination, size: entry.size, url: "")!
            state.creating(attempt)
            if entry.cancelled == true { state.cancel(attempt) }
            if let outcome = entry.outcome {
              state.downloaded(attempt, success: outcome, reason: entry.reason)
              state.completed(attempt, error: nil)
            }
          }
        }
      }
    } catch { journalError = error }
    let config = URLSessionConfiguration.background(withIdentifier: Self.sessionID)
    config.sessionSendsLaunchEvents = true
    config.isDiscretionary = false
    config.httpMaximumConnectionsPerHost = 3
    let delegates = OperationQueue()
    delegates.maxConcurrentOperationCount = 1
    session = URLSession(configuration: config, delegate: self, delegateQueue: delegates)
    let timer = DispatchSource.makeTimerSource(queue: control)
    timer.schedule(deadline: .now() + 1, repeating: 1)
    timer.setEventHandler { [weak self] in self?.flush() }
    retry = timer
    timer.resume()
  }
  private func persist(_ data: Data) throws { try data.write(to: journal, options: .atomic) }
  private func save() throws {
    try persist(JSONEncoder().encode(state))
    state.dirty = false
  }
  private func flush() {
    guard journalError == nil else { return }
    do {
      // Completed failures must have no destination before they can be delivered.
      for entry in state.entries.values where entry.phase == .completed && entry.success == false {
        if FileManager.default.fileExists(atPath: entry.destination) {
          try FileManager.default.removeItem(atPath: entry.destination)
        }
      }
      let token = self.token
      let pending = state.entries
      let acknowledged = try state.flush(save: { try self.persist($0) }, deliver: { entry in
        guard let token else { return false }
        return downloaderEvent(token: token, outcome: DownloadOutcome(
          id: entry.id, success: entry.success == true, reason: entry.reason))
      })
      for attempt in acknowledged {
        for signal in waiters.removeValue(forKey: attempt) ?? [] { signal.signal() }
        if let entry = pending[attempt] {
          let content = UNMutableNotificationContent()
          content.title = entry.success == true ? "Tape download complete" : "Tape download failed"
          content.body = entry.success == true ? "Your music is available on this device." : entry.reason
          UNUserNotificationCenter.current().add(UNNotificationRequest(
            identifier: "tape.downloads", content: content, trigger: nil))
        }
      }
    } catch { NSLog("[tape-downloader] retrying journal/delivery: %@", String(describing: error)) }
  }
  private func tasks() -> [URLSessionTask] {
    let ready = DispatchSemaphore(value: 0)
    var result: [URLSessionTask] = []
    session.getAllTasks { result = $0; ready.signal() }
    ready.wait()
    return result
  }
  public func attach(token: Int64) throws {
    let restored = tasks()
    try control.sync {
      if let journalError { throw journalError }
      self.token = token
      state.reconcile(restored.map(\.taskDescription))
      for task in restored {
        guard let entry = state.entry(task.taskDescription), entry.phase != .completed else { continue }
        if entry.cancelled { task.cancel() }
        else if task.state == .suspended { task.resume() }
      }
      flush()
    }
  }
  public func detach(token: Int64) throws {
    control.sync { if self.token == token { self.token = nil } }
  }
  public func active(token: Int64) throws -> [String]? {
    let snapshot = tasks()
    return control.sync {
      guard journalError == nil else { return nil }
      flush()
      return state.active(snapshot.map(\.taskDescription))
    }
  }
  public func submit(token: Int64, jobs: [DownloadJob]) throws -> [DownloadOutcome] {
    if !jobs.isEmpty {
      UNUserNotificationCenter.current().requestAuthorization(options: [.alert, .sound]) { _, _ in }
    }
    return control.sync {
      flush()
      var failures: [DownloadOutcome] = []
      for job in jobs {
        guard let url = URL(string: job.url), url.scheme == "https", url.host != nil else {
          failures.append(DownloadOutcome(id: job.id, success: false, reason: "Invalid download URL"))
          continue
        }
        if let journalError {
          failures.append(DownloadOutcome(id: job.id, success: false, reason: journalError.localizedDescription))
          continue
        }
        guard let attempt = state.insert(id: job.id, destination: job.destination, size: job.size, url: job.url) else { continue }
        do { try save() }
        catch {
          state.entries.removeValue(forKey: attempt)
          state.dirty = true
          failures.append(DownloadOutcome(id: job.id, success: false, reason: error.localizedDescription))
          continue
        }
        state.creating(attempt)
        do { try save() }
        catch {
          // Accepted durably, but no task exists. Settle through persisted delivery.
          state.completed(attempt, error: error.localizedDescription)
          flush()
          continue
        }
        let task = session.downloadTask(with: url)
        task.taskDescription = attempt
        state.created(attempt)
        // The creating record already prevents unsafe absence inference if this fails.
        flush()
        task.resume()
      }
      return failures
    }
  }
  public func cancel(token: Int64, ids: [String]) throws {
    let running = tasks()
    let signals: [DispatchSemaphore] = control.sync {
      var signals: [DispatchSemaphore] = []
      for entry in Array(state.entries.values) where ids.contains(entry.id) {
        let signal = DispatchSemaphore(value: 0)
        waiters[entry.attempt, default: []].append(signal)
        signals.append(signal)
        state.cancel(entry.attempt)
        if entry.phase != .completed {
          if let task = running.first(where: { $0.taskDescription == entry.attempt }) { task.cancel() }
          else if entry.phase == .accepted { state.completed(entry.attempt, error: nil) }
          else {
            // Submit may have created a task since the first snapshot. Never
            // block control on a session callback: a delegate can be waiting on it.
            let attempt = entry.attempt
            session.getAllTasks { tasks in
              for task in tasks where task.taskDescription == attempt { task.cancel() }
            }
          }
          // Missing creating/running tasks may still have queued delegates.
        }
      }
      flush()
      return signals
    }
    for signal in signals { signal.wait() }
  }
  public func urlSession(_ session: URLSession, downloadTask: URLSessionDownloadTask,
                         didFinishDownloadingTo location: URL) {
    control.sync {
      guard let entry = state.entry(downloadTask.taskDescription), entry.phase != .completed else { return }
      do {
        guard !entry.cancelled else { throw NSError(domain: "TapeDownload", code: 0, userInfo: [NSLocalizedDescriptionKey: "cancelled"]) }
        guard let response = downloadTask.response as? HTTPURLResponse, response.statusCode == 200 else {
          throw NSError(domain: "TapeDownload", code: 1, userInfo: [NSLocalizedDescriptionKey: "Download HTTP error"])
        }
        guard DownloadJournal.sameResource(entry.url, response.url) else {
          throw NSError(domain: "TapeDownload", code: 3, userInfo: [NSLocalizedDescriptionKey: "Download redirected"])
        }
        let bytes = try location.resourceValues(forKeys: [.fileSizeKey]).fileSize ?? -1
        guard bytes >= 0, UInt64(bytes) == entry.size else {
          throw NSError(domain: "TapeDownload", code: 2, userInfo: [NSLocalizedDescriptionKey: "Download size mismatch"])
        }
        let destination = URL(fileURLWithPath: entry.destination)
        try FileManager.default.createDirectory(at: destination.deletingLastPathComponent(), withIntermediateDirectories: true)
        if FileManager.default.fileExists(atPath: destination.path) { try FileManager.default.removeItem(at: destination) }
        try FileManager.default.moveItem(at: location, to: destination)
        state.downloaded(entry.attempt, success: true, reason: "")
      } catch { state.downloaded(entry.attempt, success: false, reason: error.localizedDescription) }
      flush()
    }
  }
  public func urlSession(_ session: URLSession, task: URLSessionTask, didCompleteWithError error: Error?) {
    control.sync {
      guard let entry = state.entry(task.taskDescription) else { return }
      // Background sessions follow redirects without a redirection delegate.
      let reason = DownloadJournal.sameResource(entry.url, task.response?.url)
        ? error?.localizedDescription : (error?.localizedDescription ?? "Download redirected")
      state.completed(entry.attempt, error: reason)
      flush()
    }
  }
  public func urlSession(_ session: URLSession, downloadTask: URLSessionDownloadTask,
                         didWriteData bytesWritten: Int64, totalBytesWritten: Int64,
                         totalBytesExpectedToWrite: Int64) {
    control.sync {
      if let entry = state.entry(downloadTask.taskDescription),
         totalBytesWritten > 0, UInt64(totalBytesWritten) > entry.size { downloadTask.cancel() }
      flush()
    }
  }
  // ADR 0005: ticket authorizes download, transfer's hash authenticates bytes.
  public func urlSession(_ session: URLSession, didReceive challenge: URLAuthenticationChallenge,
                         completionHandler: @escaping (URLSession.AuthChallengeDisposition, URLCredential?) -> Void) {
    if challenge.protectionSpace.authenticationMethod == NSURLAuthenticationMethodServerTrust,
       let trust = challenge.protectionSpace.serverTrust {
      completionHandler(.useCredential, URLCredential(trust: trust))
    } else { completionHandler(.performDefaultHandling, nil) }
  }
  public func handleBackgroundEvents(_ completion: @escaping () -> Void) {
    let finished = control.sync {
      if finishedBackgroundEvents { finishedBackgroundEvents = false; return true }
      backgroundCompletion = completion
      return false
    }
    if finished { DispatchQueue.main.async(execute: completion) }
  }
  public func urlSessionDidFinishEvents(forBackgroundURLSession session: URLSession) {
    let completion = control.sync {
      flush()
      let result = backgroundCompletion
      backgroundCompletion = nil
      finishedBackgroundEvents = result == nil
      return result
    }
    if let completion { DispatchQueue.main.async(execute: completion) }
  }
}

public class TapeDownloaderAppDelegate: ExpoAppDelegateSubscriber {
  public func application(_ application: UIApplication,
                          handleEventsForBackgroundURLSession identifier: String,
                          completionHandler: @escaping () -> Void) {
    DownloadJournal.routeBackground(identifier, own: TapeDownloaderHost.sessionID,
      completion: completionHandler, handle: { TapeDownloaderHost.shared.handleBackgroundEvents($0) })
  }
}
