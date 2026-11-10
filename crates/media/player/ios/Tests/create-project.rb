# Create a disposable simulator test project. Uses the real Swift engine,
# generated UniFFI bindings and Rust static library, without React Native.
require 'xcodeproj'
require 'fileutils'
root = File.expand_path('../../../../..', __dir__)
out = ARGV.fetch(0)
FileUtils.mkdir_p(out)
project = Xcodeproj::Project.new(File.join(out, 'TapePlayerTests.xcodeproj'))
app = project.new_target(:application, 'Host', :ios, '16.4')
File.write(File.join(out, 'Host.swift'), <<~SWIFT)
  import UIKit
  @main class App: UIResponder, UIApplicationDelegate {
    func application(_ application: UIApplication, configurationForConnecting session: UISceneSession, options: UIScene.ConnectionOptions) -> UISceneConfiguration {
      let config = UISceneConfiguration(name: "Tests", sessionRole: session.role); config.delegateClass = Scene.self; return config
    }
  }
  class Scene: UIResponder, UIWindowSceneDelegate {
    var window: UIWindow?
    func scene(_ scene: UIScene, willConnectTo session: UISceneSession, options: UIScene.ConnectionOptions) {
      guard let scene = scene as? UIWindowScene else { return }
      window = UIWindow(windowScene: scene); window?.rootViewController = UIViewController(); window?.makeKeyAndVisible()
    }
  }
SWIFT
app.source_build_phase.add_file_reference(project.main_group.new_file(File.join(out, 'Host.swift')))
tests = project.new_target(:unit_test_bundle, 'TapePlayerTests', :ios, '16.4')
tests.add_dependency(app)
generated = File.join(root, 'apps/mobile/native/ios/build/generated')
[File.join(root, 'crates/media/player/ios/TapePlayerHost.swift'), File.join(generated, 'tape_player.swift'), File.join(__dir__, 'TapePlayerTests.swift')].each do |file|
  tests.source_build_phase.add_file_reference(project.main_group.new_file(file))
end
tests.frameworks_build_phase.add_file_reference(project.main_group.new_file(File.join(root, 'target/aarch64-apple-ios-sim/release/libtape_mobile.a')))
%w[AVFoundation MediaPlayer UIKit Security SystemConfiguration].each { |framework| tests.add_system_framework(framework) }
[app, tests].each do |target|
  target.build_configurations.each do |config|
    config.build_settings.merge!('SWIFT_VERSION' => '5.0', 'GENERATE_INFOPLIST_FILE' => 'YES', 'INFOPLIST_KEY_UIApplicationSceneManifest_Generation' => 'YES', 'PRODUCT_BUNDLE_IDENTIFIER' => "com.tape.tests.#{target.name}", 'CODE_SIGNING_ALLOWED' => 'NO', 'TARGETED_DEVICE_FAMILY' => '1,2')
  end
end
tests.build_configurations.each do |config|
  config.build_settings.merge!('LIBRARY_SEARCH_PATHS' => [File.join(root, 'target/aarch64-apple-ios-sim/release')], 'TEST_HOST' => '$(BUILT_PRODUCTS_DIR)/Host.app/Host', 'BUNDLE_LOADER' => '$(TEST_HOST)', 'OTHER_SWIFT_FLAGS' => ['$(inherited)', '-Xcc', "-fmodule-map-file=#{generated}/tape_playerFFI.modulemap"], 'OTHER_LDFLAGS' => ['$(inherited)', '-lc++', '-lsqlite3'])
end
scheme = Xcodeproj::XCScheme.new
scheme.add_build_target(app)
scheme.add_test_target(tests)
scheme.set_launch_target(app)
scheme.save_as(project.path, 'TapePlayerTests', true)
project.save
