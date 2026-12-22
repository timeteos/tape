Pod::Spec.new do |s|
  s.name = 'TapeRendezvousNative'
  s.version = '0.0.0'
  s.summary = 'Tape direct connections between two devices'
  s.homepage = 'https://example.com'
  s.author = 'timo'
  s.source = { git: '' }
  s.platforms = { :ios => '16.4' }
  s.static_framework = true
  s.frameworks = 'Network', 'NetworkExtension', 'CoreBluetooth'
  s.dependency 'ExpoModulesCore'
  bridge = File.expand_path('../../../../apps/mobile/native/ios', __dir__)
  raise 'Tape binding generation failed' unless system('bash', File.join(bridge, 'build-rust.sh'))
  s.source_files = 'TapeRendezvousHost.swift', 'ApplePeer.swift', 'AndroidHotspot.swift', 'HotspotSignal.swift', 'build/generated/TapeRendezvous.swift', 'build/generated/TapeRendezvousFFI.h'
  s.preserve_paths = 'build/generated/*'
  s.pod_target_xcconfig = {
    'EXCLUDED_ARCHS[sdk=iphonesimulator*]' => 'x86_64',
    'SWIFT_INCLUDE_PATHS' => '$(PODS_TARGET_SRCROOT)/build/generated',
    'OTHER_SWIFT_FLAGS' => '$(inherited) -Xcc -fmodule-map-file="$(PODS_TARGET_SRCROOT)/build/generated/TapeRendezvousFFI.modulemap"'
  }
  s.script_phase = {
    :name => 'Build Tape Rust and rendezvous bindings',
    :script => 'bash "${PODS_TARGET_SRCROOT}/../../../../apps/mobile/native/ios/build-rust.sh"',
    :execution_position => :before_compile,
    :always_out_of_date => '1'
  }
end
