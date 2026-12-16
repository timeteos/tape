Pod::Spec.new do |s|
  s.name = 'TapePlayerNative'
  s.version = '0.0.0'
  s.summary = 'Tape AVQueuePlayer host and system media controls'
  s.homepage = 'https://example.com'
  s.author = 'timo'
  s.source = { git: '' }
  s.platforms = { :ios => '16.4' }
  s.static_framework = true
  s.frameworks = 'AVFoundation', 'MediaPlayer', 'UIKit'
  bridge = File.expand_path('../../../../apps/mobile/native/ios', __dir__)
  raise 'Tape binding generation failed' unless system('bash', File.join(bridge, 'build-rust.sh'))
  s.source_files = 'TapePlayerHost.swift', 'build/generated/tape_player.swift', 'build/generated/tape_playerFFI.h'
  s.preserve_paths = 'build/generated/*'
  s.pod_target_xcconfig = {
    'EXCLUDED_ARCHS[sdk=iphonesimulator*]' => 'x86_64',
    'SWIFT_INCLUDE_PATHS' => '$(PODS_TARGET_SRCROOT)/build/generated',
    'OTHER_SWIFT_FLAGS' => '$(inherited) -Xcc -fmodule-map-file="$(PODS_TARGET_SRCROOT)/build/generated/tape_playerFFI.modulemap"'
  }
  # Its generated bindings are compiled here: they must be regenerated before,
  # or a changed player interface builds against the old ones and the app
  # crashes when it installs the player host.
  s.script_phase = {
    :name => 'Build Tape Rust and player bindings',
    :script => 'bash "${PODS_TARGET_SRCROOT}/../../../../apps/mobile/native/ios/build-rust.sh"',
    :execution_position => :before_compile,
    :always_out_of_date => '1'
  }
end
