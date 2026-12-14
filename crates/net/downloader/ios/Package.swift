// swift-tools-version: 5.9
import PackageDescription

let package = Package(
  name: "TapeDownloadJournalTests",
  platforms: [.macOS(.v13)],
  targets: [
    .target(name: "DownloadJournal", path: ".", exclude: [
      "JournalTests", "TapeDownloaderHost.swift", "TapeDownloaderNative.podspec",
      "build", "DownloadActivityAttributes.swift", "DownloadActivityWidget.swift", "DownloadActivityController.swift"
    ], sources: ["DownloadJournal.swift", "DownloadProgress.swift"]),
    .testTarget(name: "DownloadJournalTests", dependencies: ["DownloadJournal"], path: "JournalTests/Tests")
  ]
)
