import Foundation
import Security
import UserNotifications
import ExpoModulesCore
import UIKit

// Every state transition and destination operation runs on control. Delegates
// synchronously enter it while URLSession's temporary download file is valid.
public final class TapeDownloaderHost: NSObject, DownloaderHost, URLSessionDownloadDelegate, @unchecked Sendable {
  public static let shared = TapeDownloaderHost()
  public static let sessionID = "com.timo-obrecht.tape.downloads"
  public static func install() { installDownloaderHost(host: shared) }
  private let control = DispatchQueue(label: "tape.downloads.control")
  private var state = DownloadJournal()
  private var token: Int64?
  private var knownTasks: [String: URLSessionTask] = [:]
  private var backgroundCompletion: (() -> Void)?
  private var finishedBackgroundEvents = false
  private let journal: URL
  private var session: URLSession!
  private var progress = DownloadProgress()
  private var idleSince: Date?
  private var progressDirty = false
  private var lastProgress: [String: TimeInterval] = [:]
  private var retry: DispatchSourceTimer?

  private override init() {
    let base = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
      .appendingPathComponent("tape/downloader")
    journal = base.appendingPathComponent("jobs.json")
    super.init()
    let progressURL = base.appendingPathComponent("progress.json")
    if let data = try? Data(contentsOf: progressURL), let restored = try? JSONDecoder().decode(DownloadProgress.self, from: data) { progress = restored }
    if FileManager.default.fileExists(atPath: journal.path) {
      do { state = try DownloadJournal.restore(Data(contentsOf: journal)) }
      catch { NSLog("[tape-downloader] discarding unreadable/old journal: %@", String(describing: error)) }
    }
    for entry in state.entries.values where entry.phase == .running && !entry.silent {
      progress.register(entry.attempt, size: entry.size)
    }
    let config = URLSessionConfiguration.background(withIdentifier: Self.sessionID)
    config.sessionSendsLaunchEvents = true
    config.isDiscretionary = false
    config.httpMaximumConnectionsPerHost = 3
    let delegates = OperationQueue()
    delegates.maxConcurrentOperationCount = 1
    session = URLSession(configuration: config, delegate: self, delegateQueue: delegates)
    // Start the 10-second missing-task grace only after getAllTasks returns.
    session.getAllTasks { tasks in
      self.control.async {
        for task in tasks {
          self.knownTasks[self.tag(task)] = task
        }
        self.execute(self.state.reconcile(Array(self.knownTasks.keys), now: ProcessInfo.processInfo.systemUptime))
        self.flush()
      }
    }
    let timer = DispatchSource.makeTimerSource(queue: control)
    timer.schedule(deadline: .now() + 1, repeating: 1)
    timer.setEventHandler { [weak self] in
      guard let self else { return }
      self.execute(self.state.tick(now: ProcessInfo.processInfo.systemUptime))
      self.flush()
      self.publishProgress()
    }
    retry = timer
    timer.resume()
  }
  // The journal keeps destinations relative to Application Support, as the
  // bridge spells it (it gives Rust its files' folder from the same call):
  // iOS moves the app's container when the app is installed again.
  // URLSession's temporary files are absolute: they are never journaled.
  private static let root = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0].path + "/"
  // A file inside Application Support: never the folder itself, never `..`.
  private static func relative(_ path: String) -> String? {
    guard path.hasPrefix(root) else { return nil }
    let relative = String(path.dropFirst(root.count))
    let parts = relative.split(separator: "/", omittingEmptySubsequences: false)
    guard !relative.isEmpty, !parts.contains(where: { $0.isEmpty || $0 == "." || $0 == ".." }) else { return nil }
    return relative
  }
  private static func absolute(_ path: String) -> String {
    path.hasPrefix("/") ? path : root + path
  }
  private func tag(_ task: URLSessionTask) -> String {
    task.taskDescription ?? "untagged:\(task.taskIdentifier)"
  }
  private func persist(_ data: Data) throws {
    try FileManager.default.createDirectory(at: journal.deletingLastPathComponent(), withIntermediateDirectories: true)
    try data.write(to: journal, options: .atomic)
  }
  @discardableResult
  private func execute(_ effects: [DownloadJournal.Effect]) -> [DownloadOutcome] {
    var failures: [DownloadOutcome] = []
    for effect in effects {
      switch effect {
      case .create(let entry):
        let task = session.downloadTask(with: URL(string: entry.url)!)
        task.taskDescription = entry.attempt
        knownTasks[entry.attempt] = task
        failures += execute(state.taskCreated(entry))
      case .resume(let attempt):
        if let entry = state.entry(attempt), !entry.silent, progress.jobs[attempt] == nil {
          progress.register(attempt, size: entry.size); progressDirty = true; idleSince = nil
        }
        if let task = knownTasks[attempt], task.state == .suspended { task.resume() }
      case .cancel(let attempt):
        knownTasks.removeValue(forKey: attempt)?.cancel()
      case .delete(let path):
        do { try FileManager.default.removeItem(atPath: Self.absolute(path)) }
        catch let error as NSError where error.domain == NSCocoaErrorDomain && error.code == NSFileNoSuchFileError {}
        catch { NSLog("[tape-downloader] file removal failed: %@", String(describing: error)) }
      case .move(let attempt, let temporary, let relative):
        do {
          let path = Self.absolute(relative)
          let destination = URL(fileURLWithPath: path)
          try FileManager.default.createDirectory(at: destination.deletingLastPathComponent(), withIntermediateDirectories: true)
          if FileManager.default.fileExists(atPath: path) { try FileManager.default.removeItem(at: destination) }
          try FileManager.default.moveItem(atPath: temporary, toPath: path)
          failures += execute(state.moved(attempt, error: nil))
        } catch {
          failures += execute(state.moved(attempt, temporary: temporary, error: error.localizedDescription,
                                          kind: DownloadKind.file(error)))
        }
      case .persist(let data, let submitted):
        do {
          try persist(data)
          failures += execute(state.persisted(submitted))
        } catch {
          NSLog("[tape-downloader] retrying journal: %@", String(describing: error))
          failures += execute(state.persistenceFailed(submitted, reason: error.localizedDescription))
        }
      case .deliver(let entry):
        if let job = progress.jobs[entry.attempt], job.success == nil {
          if entry.reason == "cancelled" { progress.cancel(entry.attempt) }
          else { progress.complete(entry.attempt, success: entry.success == true) }
          progressDirty = true
        }
        lastProgress.removeValue(forKey: entry.attempt)
        if state.needsDelivery(entry.attempt), let token, downloaderEvent(token: token, outcome: DownloadOutcome(
          id: entry.id, success: entry.success == true, reason: entry.reason, kind: Self.kind(entry))) {
          state.acknowledge(entry.attempt)

        }
      case .rejected(let entry, let reason):
        failures.append(DownloadOutcome(id: entry.id, success: false, reason: reason, kind: .local))
      }
    }
    return failures
  }
  private static func kind(_ entry: DownloadJournal.Entry) -> DownloadFailureKind {
    if entry.reason == "cancelled" { return .cancelled }
    if entry.kind == DownloadKind.local { return .local }
    if entry.kind == DownloadKind.noSpace { return .noSpace }
    return .peer
  }
  private func publishProgress(completion: (() -> Void)? = nil) {
    guard progress.total > 0 else {
      if let completion { DispatchQueue.main.async { DownloadActivityController.shared.completeAfterUpdates(completion) } }
      return
    }
    if progress.running == 0 && progress.finishedAt == nil {
      if idleSince == nil { idleSince = Date() }
      if Date().timeIntervalSince(idleSince!) >= 2 { progress.finishedAt = Date(); progressDirty = true }
    } else if progress.running > 0 { idleSince = nil }
    let notifyCompletion = progress.finishedAt != nil && progress.completionNotified != true
    if notifyCompletion { progress.completionNotified = true; progressDirty = true }
    if progressDirty {
      do {
        let url = journal.deletingLastPathComponent().appendingPathComponent("progress.json")
        try JSONEncoder().encode(progress).write(to: url, options: .atomic)
        progressDirty = false
      } catch { NSLog("[tape-downloader] progress persistence: %@", error.localizedDescription) }
    }
    let snapshot = progress
    DispatchQueue.main.async { DownloadActivityController.shared.update(snapshot, notifyCompletion: notifyCompletion, completion: completion) }
  }
  private func flush() { execute(state.retry()) }
  public func attach(token: Int64) throws {
    control.sync { self.token = token; flush() }
  }
  public func detach(token: Int64) throws {
    control.sync { if self.token == token { self.token = nil } }
  }
  public func active(token: Int64) throws -> [String]? {
    control.sync {
      flush()
      return state.active(knownTasks.values.filter {
        $0.state == .running || $0.state == .suspended
      }.map { tag($0) })
    }
  }
  public func submit(token: Int64, jobs: [DownloadJob]) throws -> [DownloadOutcome] {
    if jobs.contains(where: { !$0.silent }) {
      UNUserNotificationCenter.current().requestAuthorization(options: [.alert, .sound]) { _, _ in }
    }
    return control.sync {
      flush()
      var failures: [DownloadOutcome] = []
      for job in jobs {
        guard let url = URL(string: job.url), url.scheme == "https", url.host != nil else {
          failures.append(DownloadOutcome(id: job.id, success: false, reason: "Invalid download URL", kind: .peer))
          continue
        }
        guard let destination = Self.relative(job.destination) else {
          failures.append(DownloadOutcome(id: job.id, success: false,
                                          reason: "Download destination outside the app", kind: .local))
          continue
        }
        failures += execute(state.submit(id: job.id, destination: destination, size: job.size, url: job.url, silent: job.silent))
      }
      publishProgress()
      return failures
    }
  }
  public func cancel(token: Int64, ids: [String]) throws {
    control.sync { execute(state.cancel(ids: ids)); flush() }
  }
  public func urlSession(_ session: URLSession, downloadTask: URLSessionDownloadTask,
                         didFinishDownloadingTo location: URL) {
    control.sync {
      var bytes: Int?
      var fileError: Error?
      do { bytes = try location.resourceValues(forKeys: [.fileSizeKey]).fileSize }
      catch { fileError = error }
      execute(state.received(downloadTask.taskDescription, temporary: location.path,
        status: (downloadTask.response as? HTTPURLResponse)?.statusCode,
        response: downloadTask.response?.url, bytes: bytes, fileError: fileError))
      flush()
    }
  }
  public func urlSession(_ session: URLSession, task: URLSessionTask, didCompleteWithError error: Error?) {
    control.sync {
      knownTasks.removeValue(forKey: tag(task))
      execute(state.complete(task.taskDescription, error: error?.localizedDescription,
                             kind: error.flatMap(DownloadKind.session)))
      flush()
    }
  }
  public func urlSession(_ session: URLSession, downloadTask: URLSessionDownloadTask,
                         didWriteData bytesWritten: Int64, totalBytesWritten: Int64,
                         totalBytesExpectedToWrite: Int64) {
    control.sync {
      if let attempt = downloadTask.taskDescription {
        progress.progress(attempt, bytes: totalBytesWritten); progressDirty = true
        // Rust's progress watch, every 250 ms per job at most, while attached.
        let now = ProcessInfo.processInfo.systemUptime
        if let token, let entry = state.entry(attempt), entry.phase == .running,
           now - (lastProgress[attempt] ?? 0) >= 0.25 {
          lastProgress[attempt] = now
          downloaderProgress(token: token, id: entry.id, bytes: UInt64(max(totalBytesWritten, 0)))
        }
      }
      execute(state.progress(downloadTask.taskDescription, bytes: totalBytesWritten))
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
    if finished { DispatchQueue.main.async { DownloadActivityController.shared.completeAfterUpdates(completion) } }
  }
  public func urlSessionDidFinishEvents(forBackgroundURLSession session: URLSession) {
    control.sync {
      flush()
      if progress.total > 0 && progress.running == 0 && progress.finishedAt == nil {
        progress.finishedAt = Date(); progressDirty = true
      }
      let completion = backgroundCompletion
      backgroundCompletion = nil
      finishedBackgroundEvents = completion == nil
      publishProgress(completion: completion)
    }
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
