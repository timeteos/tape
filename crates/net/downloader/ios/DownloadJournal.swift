import Foundation

// Pure state machine. The host executes effects synchronously on its control queue.
// Only entries are durable: delivery acknowledgements and grace deadlines are process local.
struct DownloadJournal {
  enum Phase: String, Codable { case running, terminal }
  struct Entry: Codable, Equatable {
    let id: String
    let attempt: String
    // Relative to Application Support: iOS moves the app's container when the
    // app is installed again, while the journal and its downloads carry on.
    let destination: String
    let size: UInt64
    let url: String
    let silent: Bool
    var phase: Phase = .running
    var success: Bool?
    var reason = ""
    // Whose side a failure was on (DownloadKind); nil: the peer's, or "cancelled" by reason.
    var kind: String? = nil
  }
  enum Effect {
    case create(Entry), resume(String), cancel(String)
    case delete(String), move(String, String, String) // attempt, temporary, destination
    case persist(Data, Entry?) // non-nil: transactional submit, then resume
    case deliver(Entry), rejected(Entry, String)
  }
  private static let diskVersion = 0
  private struct Disk: Codable {
    let version: Int
    let entries: [String: Entry]
  }
  private(set) var entries: [String: Entry] = [:]
  private var delivered: Set<String> = []
  private var missing: [String: TimeInterval] = [:]
  private var dirty = false
  private var reconciled = false
  static let completionGrace: TimeInterval = 10

  static func restore(_ data: Data) throws -> Self {
    let disk = try JSONDecoder().decode(Disk.self, from: data)
    guard disk.version == diskVersion else {
      throw NSError(domain: "TapeDownloadJournal", code: 1,
        userInfo: [NSLocalizedDescriptionKey: "Unsupported journal version"])
    }
    var state = Self()
    state.entries = disk.entries
    return state
  }
  func entry(_ tag: String?) -> Entry? {
    guard let tag else { return nil }
    return entries[tag]
  }
  private func snapshot(replacing entry: Entry? = nil) -> Data {
    var next = entries.filter { !delivered.contains($0.key) }
    if let entry {
      next = next.filter { $0.value.id != entry.id }
      next[entry.attempt] = entry
    }
    // All fields are JSON primitives; encoding cannot fail.
    return try! JSONEncoder().encode(Disk(version: Self.diskVersion, entries: next))
  }
  func submit(id: String, destination: String, size: UInt64, url: String, silent: Bool) -> [Effect] {
    let entry = Entry(id: id, attempt: UUID().uuidString, destination: destination, size: size, url: url, silent: silent)
    guard !entries.values.contains(where: { $0.id == id && $0.phase == .running }) else {
      return [.rejected(entry, "Download already running")]
    }
    return [.create(entry)]
  }
  func taskCreated(_ entry: Entry) -> [Effect] { [.persist(snapshot(replacing: entry), entry)] }
  mutating func persisted(_ submitted: Entry?) -> [Effect] {
    for attempt in delivered { entries.removeValue(forKey: attempt); missing.removeValue(forKey: attempt) }
    delivered.removeAll()
    dirty = false
    guard let submitted else { return [] }
    entries = entries.filter { $0.value.id != submitted.id }
    entries[submitted.attempt] = submitted
    return [.resume(submitted.attempt)]
  }
  func persistenceFailed(_ submitted: Entry?, reason: String) -> [Effect] {
    guard let submitted else { return [] }
    return [.cancel(submitted.attempt), .rejected(submitted, reason)]
  }
  mutating func acknowledge(_ attempt: String) {
    delivered.insert(attempt)
    dirty = true
  }
  func needsDelivery(_ attempt: String) -> Bool {
    entries[attempt]?.phase == .terminal && !delivered.contains(attempt)
  }
  func retry() -> [Effect] {
    var effects: [Effect] = dirty ? [.persist(snapshot(), nil)] : []
    effects += entries.values.filter { $0.phase == .terminal && !delivered.contains($0.attempt) }.map { .deliver($0) }
    return effects
  }
  mutating func cancel(ids: [String]) -> [Effect] {
    var effects: [Effect] = []
    for var entry in entries.values where ids.contains(entry.id) && !delivered.contains(entry.attempt) {
      entry.phase = .terminal
      entry.success = false
      entry.reason = "cancelled"
      entries[entry.attempt] = entry
      missing.removeValue(forKey: entry.attempt)
      dirty = true
      effects += [.cancel(entry.attempt), .delete(entry.destination)]
    }
    return effects + retry()
  }
  mutating func finish(_ attempt: String?, temporary: String, error: String?, kind: String? = nil) -> [Effect] {
    guard let entry = entry(attempt), entry.phase == .running else { return [.delete(temporary)] }
    if let error {
      return [.delete(temporary)] + complete(entry.attempt, error: error, kind: kind)
    }
    return [.move(entry.attempt, temporary, entry.destination)]
  }
  mutating func received(_ attempt: String?, temporary: String, status: Int?,
                         response: URL?, bytes: Int?, fileError: Error?) -> [Effect] {
    guard let entry = entry(attempt), entry.phase == .running else { return [.delete(temporary)] }
    let error: String?
    if let fileError { error = fileError.localizedDescription }
    else if status != 200 { error = "Download HTTP error" }
    else if !Self.sameResource(entry.url, response) { error = "Download redirected" }
    else if bytes == nil || bytes! < 0 || UInt64(bytes!) != entry.size { error = "Download size mismatch" }
    else { error = nil }
    return finish(attempt, temporary: temporary, error: error, kind: fileError.map(DownloadKind.file))
  }
  mutating func progress(_ attempt: String?, bytes: Int64) -> [Effect] {
    guard let entry = entry(attempt), entry.phase == .running,
          bytes > 0, UInt64(bytes) > entry.size else { return [] }
    return [.cancel(entry.attempt)] + complete(entry.attempt, error: "Download size mismatch")
  }
  mutating func moved(_ attempt: String, temporary: String? = nil, error: String?, kind: String? = nil) -> [Effect] {
    guard entries[attempt]?.phase == .running else { return [] }
    entries[attempt]?.success = error == nil
    let discard: [Effect] = error != nil ? temporary.map { [.delete($0)] } ?? [] : []
    return discard + complete(attempt, error: error, kind: kind)
  }
  mutating func complete(_ attempt: String?, error: String?, kind: String? = nil) -> [Effect] {
    guard var entry = entry(attempt), entry.phase == .running else { return [] }
    if let error { entry.success = false; entry.reason = error; entry.kind = kind }
    else if entry.success == nil { entry.success = false; entry.reason = "Download completed without a file" }
    entry.phase = .terminal
    entries[entry.attempt] = entry
    missing.removeValue(forKey: entry.attempt)
    dirty = true
    return (entry.success == false ? [.delete(entry.destination)] : []) + retry()
  }
  mutating func reconcile(_ tags: [String?], now: TimeInterval) -> [Effect] {
    reconciled = true
    let present = Set(tags.compactMap { $0 })
    var effects: [Effect] = []
    for tag in tags {
      if let tag {
        if entry(tag)?.phase != .running { effects.append(.cancel(tag)) }
        else { effects.append(.resume(tag)) }
      }
    }
    for entry in entries.values where entry.phase == .running && !present.contains(entry.attempt) {
      if missing[entry.attempt] == nil { missing[entry.attempt] = now + Self.completionGrace }
    }
    for tag in present { missing.removeValue(forKey: tag) }
    return effects
  }
  mutating func tick(now: TimeInterval) -> [Effect] {
    var effects: [Effect] = []
    for (attempt, deadline) in missing where now >= deadline {
      effects += complete(attempt, error: "interrupted")
    }
    return effects
  }
  func active(_ tags: [String?]) -> [String]? {
    guard reconciled, missing.isEmpty, tags.allSatisfy({ entry($0)?.phase == .running }) else { return nil }
    let present = Set(tags.compactMap { $0 })
    guard entries.values.allSatisfy({ $0.phase == .terminal || present.contains($0.attempt) }) else { return nil }
    return Array(Set(entries.values.filter { $0.phase == .running }.map(\.id)))
  }
  static func sameResource(_ requested: String, _ response: URL?) -> Bool {
    guard let a = URLComponents(string: requested), let response,
          let b = URLComponents(url: response, resolvingAgainstBaseURL: false) else { return false }
    return a.scheme?.lowercased() == b.scheme?.lowercased()
      && a.host?.lowercased() == b.host?.lowercased()
      && (a.port ?? 443) == (b.port ?? 443) && a.percentEncodedPath == b.percentEncodedPath
  }
  static func routeBackground(_ identifier: String, own: String,
                              completion: @escaping () -> Void, handle: (@escaping () -> Void) -> Void) {
    if identifier == own { handle(completion) } else { completion() }
  }
}

// Whose side a failure was on, as Rust's DownloadFailureKind (ADR 0005): only the
// peer's makes Rust ask another device. Stored in Entry.kind; nil is the peer's.
enum DownloadKind {
  static let local = "local"
  static let noSpace = "nospace"
  // A file operation failed: a full disk, or another write failure.
  static func file(_ error: Error) -> String {
    let error = error as NSError
    let chain = [error] + [error.userInfo[NSUnderlyingErrorKey] as? NSError].compactMap { $0 }
    let full = chain.contains {
      ($0.domain == NSCocoaErrorDomain && $0.code == NSFileWriteOutOfSpaceError)
        || ($0.domain == NSPOSIXErrorDomain && ($0.code == Int(ENOSPC) || $0.code == Int(EDQUOT)))
    }
    return full ? noSpace : local
  }
  // A URLSession error: this device's when it could not write the file, else the peer's (nil).
  static func session(_ error: Error) -> String? {
    let ns = error as NSError
    let fileCodes = [NSURLErrorCannotCreateFile, NSURLErrorCannotOpenFile, NSURLErrorCannotWriteToFile,
                     NSURLErrorCannotMoveFile, NSURLErrorCannotCloseFile, NSURLErrorCannotRemoveFile]
    if ns.domain == NSURLErrorDomain && fileCodes.contains(ns.code) { return file(error) }
    return file(error) == noSpace ? noSpace : nil
  }
}
