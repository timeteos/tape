import ActivityKit

struct DownloadActivityAttributes: ActivityAttributes {
  struct ContentState: Codable, Hashable {
    var completed: Int
    var total: Int
    var cancelled: Int
    var failed: Int
    var bytes: Double
    var expected: Double
    var finished: Bool
    var fraction: Double {
      if finished { return 1 }
      return expected > 0 ? min(1, bytes / expected) : Double(completed) / Double(max(1, total))
    }
  }
}
