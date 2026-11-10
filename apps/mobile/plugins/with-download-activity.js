const { withXcodeProject, withInfoPlist } = require('@expo/config-plugins');
const fs = require('fs');
const path = require('path');
const NAME = 'TapeDownloads';

module.exports = function withDownloadActivity(config) {
  config = withInfoPlist(config, (mod) => {
    mod.modResults.NSSupportsLiveActivities = true;
    return mod;
  });
  return withXcodeProject(config, (mod) => {
    const project = mod.modResults;
    const root = mod.modRequest.platformProjectRoot;
    const folder = path.join(root, NAME);
    fs.mkdirSync(folder, { recursive: true });
    const source = path.resolve(mod.modRequest.projectRoot, '../../crates/net/downloader/ios');
    for (const file of ['DownloadActivityAttributes.swift', 'DownloadActivityWidget.swift']) {
      fs.copyFileSync(path.join(source, file), path.join(folder, file));
    }
    fs.writeFileSync(path.join(folder, 'Info.plist'), `<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleDisplayName</key><string>Tape downloads</string>
<key>CFBundleIdentifier</key><string>$(PRODUCT_BUNDLE_IDENTIFIER)</string>
<key>CFBundleExecutable</key><string>$(EXECUTABLE_NAME)</string>
<key>CFBundleName</key><string>$(PRODUCT_NAME)</string>
<key>CFBundlePackageType</key><string>XPC!</string>
<key>CFBundleShortVersionString</key><string>${config.version || '1.0.0'}</string>
<key>CFBundleVersion</key><string>${config.ios?.buildNumber || '1'}</string>
<key>NSExtension</key><dict><key>NSExtensionPointIdentifier</key><string>com.apple.widgetkit-extension</string></dict>
</dict></plist>`);
    const exists = Object.values(project.pbxNativeTargetSection()).some((target) => target.name?.replaceAll('"', '') === NAME);
    if (!exists) {
      const target = project.addTarget(NAME, 'app_extension', NAME, `${config.ios.bundleIdentifier}.downloads`);
      const group = project.addPbxGroup([], NAME, NAME);
      project.addToPbxGroup(group.uuid, project.getFirstProject().firstProject.mainGroup);
      project.addBuildPhase([], 'PBXSourcesBuildPhase', 'Sources', target.uuid);
      project.addBuildPhase([], 'PBXFrameworksBuildPhase', 'Frameworks', target.uuid);
      for (const file of ['DownloadActivityAttributes.swift', 'DownloadActivityWidget.swift']) {
        project.addSourceFile(file, { target: target.uuid }, group.uuid);
      }
    }
    const configurations = project.pbxXCBuildConfigurationSection();
    const appSettings = Object.values(configurations).find((entry) => entry.buildSettings?.DEVELOPMENT_TEAM)?.buildSettings || {};
    for (const entry of Object.values(configurations)) {
      if (entry.buildSettings?.PRODUCT_NAME?.replaceAll('"', '') !== NAME) continue;
      Object.assign(entry.buildSettings, {
        INFOPLIST_FILE: `${NAME}/Info.plist`, SWIFT_VERSION: '5.0',
        IPHONEOS_DEPLOYMENT_TARGET: '16.4', TARGETED_DEVICE_FAMILY: '"1,2"',
        CODE_SIGN_STYLE: 'Automatic', ...(config.ios.appleTeamId || appSettings.DEVELOPMENT_TEAM ? { DEVELOPMENT_TEAM: config.ios.appleTeamId || appSettings.DEVELOPMENT_TEAM } : {}),
        APPLICATION_EXTENSION_API_ONLY: 'YES', GENERATE_INFOPLIST_FILE: 'NO',
        CURRENT_PROJECT_VERSION: config.ios.buildNumber || '1', MARKETING_VERSION: config.version || '1.0.0',
      });
    }
    return mod;
  });
};
