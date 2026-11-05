Pod::Spec.new do |s|
  s.name           = 'TapeMobileBridge'
  s.version        = '0.1.0'
  s.summary        = 'Tape Rust app bridge module'
  s.description    = 'Tape Rust app bridge module'
  s.author         = 'timo'
  s.homepage       = 'https://example.com'
  s.platforms      = { :ios => '15.1' }
  s.source         = { git: '' }
  s.static_framework = true

  s.dependency 'ExpoModulesCore'

  s.source_files = "**/*.{h,m,mm,swift,hpp,cpp}"
end
