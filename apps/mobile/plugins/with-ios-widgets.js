const { withEntitlementsPlist, withInfoPlist, withXcodeProject } = require('@expo/config-plugins');
const fs = require('fs');
const path = require('path');

const EXTENSION_NAME = 'TapeWidgets';

const EXTENSION_FILES = [
  ['../../crates/net/downloader/ios', 'DownloadActivityAttributes.swift'],
  ['../../crates/net/downloader/ios', 'DownloadActivityWidget.swift'],
  ['native/ios', 'PlayerWidgetState.swift'],
  ['native/ios', 'PlayerWidgetIntents.swift'],
  ['native/ios', 'TapePlayerWidget.swift'],
  ['native/ios', 'TapeWidgetsBundle.swift'],
];

// The app's font, for the player widget to set its text as the app does.
const EXTENSION_FONTS = ['IBMPlexSans-Regular.ttf', 'IBMPlexSans-SemiBold.ttf'];

module.exports = function withIosWidgets(config) {
  const bundleId = config.ios.bundleIdentifier;
  const appGroup = `group.${bundleId}`;

  config = withInfoPlist(config, (mod) => {
    mod.modResults.NSSupportsLiveActivities = true;
    mod.modResults.TapeAppGroup = appGroup;
    return mod;
  });

  config = withEntitlementsPlist(config, (mod) => {
    const groups = Array.isArray(mod.modResults['com.apple.security.application-groups'])
      ? mod.modResults['com.apple.security.application-groups']
      : [];
    if (!groups.includes(appGroup)) groups.push(appGroup);
    mod.modResults['com.apple.security.application-groups'] = groups;
    return mod;
  });

  return withXcodeProject(config, (mod) => {
    const project = mod.modResults;
    const iosRoot = mod.modRequest.platformProjectRoot;
    const projectRoot = mod.modRequest.projectRoot;
    const appName = mod.modRequest.projectName || 'Tape';

    // Copy AppIntents into the main app target so AudioPlaybackIntent runs in the host process.
    const appIntent = 'PlayerWidgetIntents.swift';
    fs.copyFileSync(path.resolve(projectRoot, 'native/ios', appIntent), path.join(iosRoot, appName, appIntent));
    if (!project.hasFile(`${appName}/${appIntent}`)) {
      const mainGroup = project.findPBXGroupKey({ name: appName }) || project.getFirstProject().firstProject.mainGroup;
      project.addSourceFile(`${appName}/${appIntent}`, { target: project.getFirstTarget().uuid }, mainGroup);
    }

    // Populate the WidgetKit extension folder (downloads Live Activity + player widget).
    const extFolder = path.join(iosRoot, EXTENSION_NAME);
    fs.mkdirSync(extFolder, { recursive: true });
    for (const [dir, file] of EXTENSION_FILES) {
      fs.copyFileSync(path.resolve(projectRoot, dir, file), path.join(extFolder, file));
    }
    for (const font of EXTENSION_FONTS) {
      fs.copyFileSync(path.resolve(projectRoot, '../../assets/fonts', font), path.join(extFolder, font));
    }

    fs.writeFileSync(
      path.join(extFolder, 'Info.plist'),
      `<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleDisplayName</key><string>Tape</string>
<key>CFBundleIdentifier</key><string>$(PRODUCT_BUNDLE_IDENTIFIER)</string>
<key>CFBundleExecutable</key><string>$(EXECUTABLE_NAME)</string>
<key>CFBundleName</key><string>$(PRODUCT_NAME)</string>
<key>CFBundlePackageType</key><string>XPC!</string>
<key>CFBundleShortVersionString</key><string>${config.version || '0.0.0'}</string>
<key>CFBundleVersion</key><string>${config.ios?.buildNumber || '1'}</string>
<key>TapeAppGroup</key><string>${appGroup}</string>
<key>UIAppFonts</key><array>${EXTENSION_FONTS.map((font) => `<string>${font}</string>`).join('')}</array>
<key>NSExtension</key><dict><key>NSExtensionPointIdentifier</key><string>com.apple.widgetkit-extension</string></dict>
</dict></plist>
`,
    );

    fs.writeFileSync(
      path.join(extFolder, `${EXTENSION_NAME}.entitlements`),
      `<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>com.apple.security.application-groups</key><array><string>${appGroup}</string></array>
</dict></plist>
`,
    );

    const exists = Object.values(project.pbxNativeTargetSection()).some(
      (target) => target?.name?.replaceAll('"', '') === EXTENSION_NAME,
    );
    if (!exists) {
      const target = project.addTarget(EXTENSION_NAME, 'app_extension', EXTENSION_NAME, `${bundleId}.widgets`);
      const group = project.addPbxGroup([], EXTENSION_NAME, EXTENSION_NAME);
      project.addToPbxGroup(group.uuid, project.getFirstProject().firstProject.mainGroup);
      project.addBuildPhase([], 'PBXSourcesBuildPhase', 'Sources', target.uuid);
      project.addBuildPhase([], 'PBXFrameworksBuildPhase', 'Frameworks', target.uuid);
      project.addBuildPhase([], 'PBXResourcesBuildPhase', 'Resources', target.uuid);
      for (const [, file] of EXTENSION_FILES) {
        project.addSourceFile(file, { target: target.uuid }, group.uuid);
      }
      for (const font of EXTENSION_FONTS) {
        project.addResourceFile(font, { target: target.uuid }, group.uuid);
      }
    }

    const configurations = project.pbxXCBuildConfigurationSection();
    const appSettings =
      Object.values(configurations).find((entry) => entry.buildSettings?.DEVELOPMENT_TEAM)?.buildSettings || {};
    const team = config.ios.appleTeamId || appSettings.DEVELOPMENT_TEAM;

    for (const entry of Object.values(configurations)) {
      if (entry.buildSettings?.PRODUCT_NAME?.replaceAll('"', '') !== EXTENSION_NAME) continue;
      Object.assign(entry.buildSettings, {
        INFOPLIST_FILE: `${EXTENSION_NAME}/Info.plist`,
        CODE_SIGN_ENTITLEMENTS: `${EXTENSION_NAME}/${EXTENSION_NAME}.entitlements`,
        SWIFT_VERSION: '5.0',
        SWIFT_ACTIVE_COMPILATION_CONDITIONS: '"$(inherited) TAPE_WIDGET_EXTENSION"',
        IPHONEOS_DEPLOYMENT_TARGET: '16.4',
        TARGETED_DEVICE_FAMILY: '"1,2"',
        CODE_SIGN_STYLE: 'Automatic',
        ...(team ? { DEVELOPMENT_TEAM: team } : {}),
        APPLICATION_EXTENSION_API_ONLY: 'YES',
        GENERATE_INFOPLIST_FILE: 'NO',
        CURRENT_PROJECT_VERSION: config.ios.buildNumber || '1',
        MARKETING_VERSION: config.version || '0.0.0',
      });
    }

    return mod;
  });
};
