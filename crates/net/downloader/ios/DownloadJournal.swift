import Foundation

// Pure attempt state, shared by the host and the command-line XCTest package.
// `creating` is persisted BEFORE calling URLSession: an absent creating/running
// task can have a queued completion and must never be inferred to be finished.
struct DownloadJournal: Codable {
  enum Phase: String, Codable { case accepted, creating, running, completed }
  struct Entry: Codable {
    let id: String
    let attempt: String
    let destination: String
    let size: UInt64
    let url: String
    var phase: Phase = .accepted
    var cancelled = false
    var success: Bool?
    var reason = ""
  }
  var entries: [String: Entry] = [:] // keyed by attempt, never by blob
  var acknowledgements: Set<String> = []
  var dirty = false

  func entry(_ tag: String?) -> Entry? {
    guard let tag, UUID(uuidString: tag) != nil else { return nil }
    return entries[tag]
  }
  mutating func insert(id: String, destination: String, size: UInt64, url: String) -> String? {
    guard !entries.values.contains(where: { $0.id == id }) else { return nil }
    let attempt = UUID().uuidString
    entries[attempt] = Entry(id: id, attempt: attempt, destination: destination, size: size, url: url)
    dirty = true
    return attempt
  }
  mutating func creating(_ attempt: String) { entries[attempt]?.phase = .creating; dirty = true }
  mutating func created(_ attempt: String) { entries[attempt]?.phase = .running; dirty = true }
  mutating func cancel(_ attempt: String) {
    guard entries[attempt] != nil, !acknowledgements.contains(attempt) else { return }
    entries[attempt]?.cancelled = true
    if entries[attempt]?.phase == .completed {
      entries[attempt]?.success = false
      entries[attempt]?.reason = "cancelled"
    }
    dirty = true
  }
  mutating func downloaded(_ attempt: String, success: Bool, reason: String) {
    guard let entry = entries[attempt], entry.phase != .completed else { return }
    entries[attempt]?.success = success
    entries[attempt]?.reason = reason
    dirty = true
  }
  mutating func completed(_ attempt: String, error: String?) {
    guard var entry = entries[attempt], entry.phase != .completed else { return }
    if entry.cancelled { entry.success = false; entry.reason = "cancelled" }
    else if let error { entry.success = false; entry.reason = error }
    else if entry.success == nil { entry.success = false; entry.reason = "Download completed without a file" }
    entry.phase = .completed
    entries[attempt] = entry
    dirty = true
  }
  mutating func reconcile(_ tags: [String?]) {
    let present = Set(tags.compactMap { $0 })
    for entry in entries.values where entry.phase == .accepted && !present.contains(entry.attempt) {
      completed(entry.attempt, error: "Download task was never created")
    }
  }
  func active(_ tags: [String?]) -> [String]? {
    guard !dirty, tags.allSatisfy({ entry($0) != nil }) else { return nil }
    let present = Set(tags.compactMap { $0 })
    guard entries.values.allSatisfy({ $0.phase == .completed || present.contains($0.attempt) }) else { return nil }
    return Array(Set(entries.values.filter { $0.phase != .completed }.map(\.id)))
  }
  // Save precedes delivery. Ack removal is saved before callers may reuse a blob.
  // On failure, memory retains explicit dirty state; the host retries on a timer.
  mutating func flush(save: (Data) throws -> Void, deliver: (Entry) -> Bool) throws -> [String] {
    if dirty { try save(JSONEncoder().encode(self)); dirty = false }
    for entry in entries.values where entry.phase == .completed && !acknowledgements.contains(entry.attempt) {
      if deliver(entry) { acknowledgements.insert(entry.attempt) }
    }
    let acknowledged = Array(acknowledgements)
    if !acknowledged.isEmpty {
      var next = self
      for attempt in acknowledged {
        next.entries.removeValue(forKey: attempt)
        next.acknowledgements.remove(attempt)
      }
      // Retain ack state on save failure; retry persistence without redelivery.
      // A process death before this save can still cause at-least-once replay.
      try save(JSONEncoder().encode(next))
      self = next
    }
    return acknowledged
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
