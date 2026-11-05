import Foundation
import Security
import UserNotifications
import ExpoModulesCore
import UIKit

// The system owns transfers. This journal owns outcomes until Rust accepts them.
// All state and file mutations run on control; URLSession delegates use a separate
// serial queue so synchronous foreign calls never block delegate completion.
public final class TapeDownloaderHost: NSObject, DownloaderHost, URLSessionDownloadDelegate, @unchecked Sendable {
  public static let shared = TapeDownloaderHost()
  public static let sessionID = "com.timo-obrecht.tape.downloads"
  public static func install() { installDownloaderHost(host: shared) }

  private struct Entry: Codable {
    let id: String
    let destination: String
    let size: UInt64
    var outcome: Bool?
    var reason: String = ""
    var cancelled: Bool?
  }
  private let control = DispatchQueue(label: "tape.downloads.control")
  private var entries: [String: Entry] = [:]
  private var token: Int64?
  private var waiters: [String: [DispatchSemaphore]] = [:]
  private var backgroundCompletion: (() -> Void)?
  private var finishedBackgroundEvents = false
  private var journalError: Error?
  private let journal: URL
  private var session: URLSession!

  private override init() {
    let base = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
      .appendingPathComponent("tape/downloader")
    journal = base.appendingPathComponent("jobs.json")
    super.init()
    do {
      try FileManager.default.createDirectory(at: base, withIntermediateDirectories: true)
      if FileManager.default.fileExists(atPath: journal.path) {
        entries = try JSONDecoder().decode([String: Entry].self, from: Data(contentsOf: journal))
      }
    } catch { journalError = error }
    let config = URLSessionConfiguration.background(withIdentifier: Self.sessionID)
    config.sessionSendsLaunchEvents = true
    config.isDiscretionary = false
    config.httpMaximumConnectionsPerHost = 3
    let delegates = OperationQueue()
    delegates.maxConcurrentOperationCount = 1
    session = URLSession(configuration: config, delegate: self, delegateQueue: delegates)
  }

  private func save() throws {
    try JSONEncoder().encode(entries).write(to: journal, options: .atomic)
  }
  private func tasks() -> [URLSessionTask] {
    let ready = DispatchSemaphore(value: 0)
    var result: [URLSessionTask] = []
    session.getAllTasks { result = $0; ready.signal() }
    ready.wait()
    return result
  }
  private func deliver() throws {
    guard let token else { return }
    for (id, entry) in entries where entry.outcome != nil {
      if downloaderEvent(token: token, outcome: DownloadOutcome(id: id, success: entry.outcome!, reason: entry.reason)) {
        entries.removeValue(forKey: id)
      }
    }
    try save()
  }
  public func attach(token: Int64) throws {
    let restored = tasks()
    let running = Set(restored.compactMap(\.taskDescription))
    try control.sync {
      if let journalError { throw journalError }
      self.token = token
      for task in restored {
        guard let id = task.taskDescription, let entry = entries[id], entry.outcome == nil else {
          task.cancel()
          continue
        }
        if entry.cancelled == true { task.cancel() }
        else if task.state == .suspended { task.resume() }
      }
      // A task may have finished while the process was absent. Its delegate
      // will deliver the result; absent tasks are settled by Rust's file check.
      try deliver()
      for (id, entry) in entries where entry.outcome == nil && !running.contains(id) {
        entries.removeValue(forKey: id)
      }
      try save()
    }
  }
  public func detach(token: Int64) throws {
    control.sync { if self.token == token { self.token = nil } }
  }
  public func active(token: Int64) throws -> [String]? {
    let running = tasks().compactMap(\.taskDescription)
    return control.sync {
      Array(Set(running + entries.values.filter { $0.outcome == nil }.map(\.id)))
    }
  }
  public func submit(token: Int64, jobs: [DownloadJob]) throws -> [DownloadOutcome] {
    if !jobs.isEmpty {
      UNUserNotificationCenter.current().requestAuthorization(options: [.alert, .sound]) { _, _ in }
    }
    return control.sync {
      var failures: [DownloadOutcome] = []
      for job in jobs {
        if entries[job.id] != nil { continue }
        guard let url = URL(string: job.url), url.scheme == "https", url.host != nil else {
          failures.append(DownloadOutcome(id: job.id, success: false, reason: "Invalid download URL"))
          continue
        }
        entries[job.id] = Entry(id: job.id, destination: job.destination, size: job.size)
        do { try save() }
        catch {
          entries.removeValue(forKey: job.id)
          failures.append(DownloadOutcome(id: job.id, success: false, reason: error.localizedDescription))
          continue
        }
        let task = session.downloadTask(with: url)
        task.taskDescription = job.id
        task.resume()
      }
      return failures
    }
  }
  public func cancel(token: Int64, ids: [String]) throws {
    let running = tasks()
    let signals: [DispatchSemaphore] = control.sync {
      ids.compactMap { id in
        guard entries[id]?.outcome == nil, entries[id] != nil else { return nil }
        guard let task = running.first(where: { $0.taskDescription == id }) else {
          finish(id, success: false, reason: "cancelled")
          return nil
        }
        let signal = DispatchSemaphore(value: 0)
        entries[id]?.cancelled = true
        do { try save() }
        catch { NSLog("[tape-downloader] cancellation journal: %@", String(describing: error)) }
        waiters[id, default: []].append(signal)
        task.cancel()
        return signal
      }
    }
    for signal in signals { signal.wait() }
  }
  private func finish(_ id: String, success: Bool, reason: String) {
    guard var entry = entries[id], entry.outcome == nil else { return }
    if !success { try? FileManager.default.removeItem(atPath: entry.destination) }
    entry.outcome = success
    entry.reason = reason
    entries[id] = entry
    do { try save(); try deliver() }
    catch { NSLog("[tape-downloader] outcome journal: %@", String(describing: error)) }
    for signal in waiters.removeValue(forKey: id) ?? [] { signal.signal() }
    // Notification delivery is optional; transfers never depend on permission.
    let content = UNMutableNotificationContent()
    content.title = success ? "Tape download complete" : "Tape download failed"
    content.body = success ? "Your music is available on this device." : reason
    UNUserNotificationCenter.current().add(UNNotificationRequest(identifier: "tape.downloads", content: content, trigger: nil))
  }
  public func urlSession(_ session: URLSession, downloadTask: URLSessionDownloadTask,
                         didFinishDownloadingTo location: URL) {
    guard let id = downloadTask.taskDescription else { return }
    control.sync {
      guard let entry = entries[id], entry.outcome == nil else { return }
      if entry.cancelled == true {
        finish(id, success: false, reason: "cancelled")
        return
      }
      do {
        guard let response = downloadTask.response as? HTTPURLResponse, response.statusCode == 200 else {
          throw NSError(domain: "TapeDownload", code: 1, userInfo: [NSLocalizedDescriptionKey: "Download HTTP error"])
        }
        let bytes = try location.resourceValues(forKeys: [.fileSizeKey]).fileSize ?? -1
        guard bytes >= 0, UInt64(bytes) == entry.size else {
          throw NSError(domain: "TapeDownload", code: 2, userInfo: [NSLocalizedDescriptionKey: "Download size mismatch"])
        }
        let destination = URL(fileURLWithPath: entry.destination)
        try FileManager.default.createDirectory(at: destination.deletingLastPathComponent(), withIntermediateDirectories: true)
        try? FileManager.default.removeItem(at: destination)
        try FileManager.default.moveItem(at: location, to: destination)
        finish(id, success: true, reason: "")
      } catch { finish(id, success: false, reason: error.localizedDescription) }
    }
  }
  public func urlSession(_ session: URLSession, task: URLSessionTask, didCompleteWithError error: Error?) {
    guard let id = task.taskDescription else { return }
    control.sync {
      if let error { finish(id, success: false, reason: error.localizedDescription) }
    }
  }
  public func urlSession(_ session: URLSession, downloadTask: URLSessionDownloadTask,
                         didWriteData bytesWritten: Int64, totalBytesWritten: Int64,
                         totalBytesExpectedToWrite: Int64) {
    control.sync {
      if let id = downloadTask.taskDescription, let entry = entries[id],
         totalBytesWritten > 0, UInt64(totalBytesWritten) > entry.size { downloadTask.cancel() }
    }
  }
  // ADR 0005: ticket authorizes download, blob hash authenticates the bytes.
  // Trust is deliberately per-session; no process-wide trust exception.
  public func urlSession(_ session: URLSession, didReceive challenge: URLAuthenticationChallenge,
                         completionHandler: @escaping (URLSession.AuthChallengeDisposition, URLCredential?) -> Void) {
    if challenge.protectionSpace.authenticationMethod == NSURLAuthenticationMethodServerTrust,
       let trust = challenge.protectionSpace.serverTrust {
      completionHandler(.useCredential, URLCredential(trust: trust))
    } else { completionHandler(.performDefaultHandling, nil) }
  }
  public func urlSession(_ session: URLSession, task: URLSessionTask,
                         willPerformHTTPRedirection response: HTTPURLResponse, newRequest request: URLRequest,
                         completionHandler: @escaping (URLRequest?) -> Void) {
    completionHandler(nil)
  }
  public func handleBackgroundEvents(_ completion: @escaping () -> Void) {
    let finished = control.sync {
      if finishedBackgroundEvents {
        finishedBackgroundEvents = false
        return true
      }
      backgroundCompletion = completion
      return false
    }
    if finished { DispatchQueue.main.async(execute: completion) }
  }
  public func urlSessionDidFinishEvents(forBackgroundURLSession session: URLSession) {
    let completion = control.sync {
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
    guard identifier == TapeDownloaderHost.sessionID else { return }
    TapeDownloaderHost.shared.handleBackgroundEvents(completionHandler)
  }
}
