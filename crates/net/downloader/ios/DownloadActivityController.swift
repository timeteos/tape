import ActivityKit
import UIKit
import UserNotifications

/// Main queue owns ActivityKit. Updates are serialized so an old progress
/// snapshot cannot overtake completion. No per-track alerts are generated.
@MainActor
final class DownloadActivityController {
  static let shared = DownloadActivityController()
  private var pending: Task<Void, Never>?
  private var activityRequested = false
  private var last: DownloadActivityAttributes.ContentState?
  func completeAfterUpdates(_ completion: @escaping () -> Void) {
    let previous = pending
    Task { await previous?.value; completion() }
  }
  func update(_ progress: DownloadProgress, notifyCompletion: Bool, completion: (() -> Void)? = nil) {
    let state = DownloadActivityAttributes.ContentState(completed: progress.completed, total: progress.total,
      cancelled: progress.cancelled, failed: progress.failed, bytes: progress.bytes, expected: progress.expected, finished: progress.finishedAt != nil)
    if last?.finished == true && !state.finished { activityRequested = false }
    let canStart = !activityRequested && !state.finished && UIApplication.shared.applicationState == .active && ActivityAuthorizationInfo().areActivitiesEnabled
    guard state.total > 0, state != last || canStart else {
      if let completion { completeAfterUpdates(completion) }
      return
    }
    last = state
    let previous = pending
    pending = Task {
      await previous?.value
      var activity = Activity<DownloadActivityAttributes>.activities.first { $0.activityState == .active || $0.activityState == .stale }
      if activity != nil { activityRequested = true }
      if activity == nil && !activityRequested && !state.finished && UIApplication.shared.applicationState == .active && ActivityAuthorizationInfo().areActivitiesEnabled {
        do {
          activity = try Activity.request(attributes: DownloadActivityAttributes(),
            content: ActivityContent(state: state, staleDate: Date().addingTimeInterval(120)), pushType: nil)
          activityRequested = true
        } catch { NSLog("[tape-downloader] Live Activity unavailable: %@", error.localizedDescription) }
      }
      if let activity {
        let content = ActivityContent(state: state, staleDate: state.finished ? nil : Date().addingTimeInterval(120))
        if state.finished { await activity.end(content, dismissalPolicy: .after(Date().addingTimeInterval(60))) }
        else { await activity.update(content) }
      } else if state.finished && notifyCompletion {
        let content = UNMutableNotificationContent()
        content.title = "Tape downloads finished"
        content.body = "\(state.completed - state.failed - state.cancelled) of \(state.total) tracks downloaded" + (state.failed > 0 ? " · \(state.failed) failed" : "") + (state.cancelled > 0 ? " · \(state.cancelled) cancelled" : "")
        try? await UNUserNotificationCenter.current().add(UNNotificationRequest(identifier: "tape.downloads", content: content, trigger: nil))
      }
      completion?()
    }
  }
}
