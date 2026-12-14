import Foundation

/// One aggregate for all submissions that overlap (including refill batches).
/// Attempt identity makes duplicate URLSession/delivery callbacks harmless.
struct DownloadProgress: Codable {
  struct Job: Codable {
    var size: UInt64
    var bytes: UInt64 = 0
    var success: Bool?
    var cancelled: Bool?
  }
  private(set) var jobs: [String: Job] = [:]
  var completionNotified: Bool?
  var finishedAt: Date?
  var total: Int { jobs.count }
  var completed: Int { jobs.values.filter { $0.success != nil }.count }
  var failed: Int { jobs.values.filter { $0.success == false && $0.cancelled != true }.count }
  var cancelled: Int { jobs.values.filter { $0.cancelled == true }.count }
  var running: Int { total - completed }
  var bytes: Double { jobs.values.reduce(0) { $0 + Double($1.bytes) } }
  var expected: Double { jobs.values.reduce(0) { $0 + Double($1.size) } }
  mutating func register(_ attempt: String, size: UInt64) {
    guard jobs[attempt] == nil else { return }
    if finishedAt != nil { jobs.removeAll(); finishedAt = nil; completionNotified = false }
    if jobs[attempt] == nil { jobs[attempt] = Job(size: size) }
  }
  mutating func cancel(_ attempt: String) {
    guard var job = jobs[attempt], job.success == nil else { return }
    job.success = false; job.cancelled = true; jobs[attempt] = job
  }
  mutating func progress(_ attempt: String, bytes: Int64) {
    guard var job = jobs[attempt], job.success == nil else { return }
    job.bytes = max(job.bytes, min(job.size, UInt64(max(0, bytes))))
    jobs[attempt] = job
  }
  mutating func complete(_ attempt: String, success: Bool) {
    guard var job = jobs[attempt], job.success == nil else { return }
    job.success = success
    if success { job.bytes = job.size }
    jobs[attempt] = job
  }
}
