Pod::Spec.new do |s|
  s.name             = 'core_bridge'
  s.version          = '0.0.0'
  s.summary          = 'Plumage client core, built from crates/client/bridge.'
  s.homepage         = 'https://github.com/Made-by-Moonlight/plumage'
  s.license          = { :type => 'Proprietary' }
  s.author           = { 'Made by Moonlight' => 'noreply@github.com' }
  s.module_name      = 'core_bridge'
  s.source           = { :path => '.' }
  s.source_files     = 'Classes/**/*'
  s.dependency 'FlutterMacOS'
  s.platform = :osx, '10.15'
  s.swift_version = '5.0'

  s.script_phase = {
    :name => 'Build Rust library',
    :script => 'sh "$PODS_TARGET_SRCROOT/../cargokit/build_pod.sh" ../../../crates/client/bridge plumage_client_bridge',
    :execution_position => :before_compile,
    :input_files => ['${BUILT_PRODUCTS_DIR}/cargokit_phony'],
    :output_files => ["${PODS_CONFIGURATION_BUILD_DIR}/core_bridge/libplumage_client_bridge.a"],
  }
  s.pod_target_xcconfig = {
    'DEFINES_MODULE' => 'YES',
    'OTHER_LDFLAGS' => '-force_load ${PODS_CONFIGURATION_BUILD_DIR}/core_bridge/libplumage_client_bridge.a',
  }
end
