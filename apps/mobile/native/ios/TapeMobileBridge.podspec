Pod::Spec.new do |s|
  s.name           = 'TapeMobileBridge'
  s.version        = '0.0.0'
  s.summary        = 'Tape Rust app bridge module'
  s.description    = 'Tape Rust app bridge module'
  s.author         = 'timo'
  s.homepage       = 'https://example.com'
  s.platforms      = { :ios => '16.4' }
  s.source         = { git: '' }
  s.static_framework = true
  s.frameworks = 'UserNotifications', 'WidgetKit', 'AVKit'

  s.dependency 'ExpoModulesCore'
  s.dependency 'TapeDownloaderNative'
  s.dependency 'TapeRendezvousNative'
  s.dependency 'TapePlayerNative'

  # Local development pods do not run prepare_command. Generate before CocoaPods
  # enumerates sources, then refresh before compilation when Rust inputs change.
  unless system('bash', File.join(__dir__, 'build-rust.sh'))
    raise 'Tape Rust / UniFFI generation failed'
  end
  s.source_files = 'TapeMobileBridgeModule.swift', 'TapeMobileRuntime.swift', 'PlayerWidgetState.swift', 'DeviceName.swift', 'OutputPicker.swift', 'build/generated/TapeMobile.swift', 'build/generated/TapeMobileFFI.h'
  s.preserve_paths = 'build/generated/*'
  s.vendored_frameworks = 'build/TapeRust.xcframework'
  s.pod_target_xcconfig = {
    'EXCLUDED_ARCHS[sdk=iphonesimulator*]' => 'x86_64',
    'SWIFT_INCLUDE_PATHS' => '$(PODS_TARGET_SRCROOT)/build/generated',
    'OTHER_SWIFT_FLAGS' => '$(inherited) -Xcc -fmodule-map-file="$(PODS_TARGET_SRCROOT)/build/generated/TapeMobileFFI.modulemap" -Xcc -fmodule-map-file="$(PODS_ROOT)/../../../../crates/net/downloader/ios/build/generated/TapeDownloaderFFI.modulemap" -Xcc -fmodule-map-file="$(PODS_ROOT)/../../../../crates/net/rendezvous/ios/build/generated/TapeRendezvousFFI.modulemap" -Xcc -fmodule-map-file="$(PODS_ROOT)/../../../../crates/media/player/ios/build/generated/tape_playerFFI.modulemap"',
    'OTHER_LDFLAGS' => '$(inherited) -lc++ -lsqlite3 -framework Security -framework SystemConfiguration'
  }
  # This XCFramework intentionally supports Apple Silicon simulators only.
  s.user_target_xcconfig = {
    'EXCLUDED_ARCHS[sdk=iphonesimulator*]' => 'x86_64',
    # Swift consumers of the pods must also be able to resolve their C modules.
    'OTHER_SWIFT_FLAGS' => '$(inherited) -Xcc -fmodule-map-file="$(PODS_ROOT)/../../native/ios/build/generated/TapeMobileFFI.modulemap" -Xcc -fmodule-map-file="$(PODS_ROOT)/../../../../crates/net/downloader/ios/build/generated/TapeDownloaderFFI.modulemap" -Xcc -fmodule-map-file="$(PODS_ROOT)/../../../../crates/net/rendezvous/ios/build/generated/TapeRendezvousFFI.modulemap" -Xcc -fmodule-map-file="$(PODS_ROOT)/../../../../crates/media/player/ios/build/generated/tape_playerFFI.modulemap"'
  }
  s.script_phase = {
    :name => 'Build Tape Rust and UniFFI',
    :script => 'bash "${PODS_TARGET_SRCROOT}/build-rust.sh"',
    :execution_position => :before_compile,
    :always_out_of_date => '1'
  }
end
