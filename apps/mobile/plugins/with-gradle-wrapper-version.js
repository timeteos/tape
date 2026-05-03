const { withDangerousMod } = require("expo/config-plugins");
const fs = require("fs/promises");
const path = require("path");

const GRADLE_VERSION = "9.0.0";

module.exports = function withGradleWrapperVersion(config) {
  return withDangerousMod(config, [
    "android",
    async (config) => {
      const wrapperPropertiesPath = path.join(
        config.modRequest.platformProjectRoot,
        "gradle",
        "wrapper",
        "gradle-wrapper.properties",
      );

      const contents = await fs.readFile(wrapperPropertiesPath, "utf8");
      const nextContents = contents.replace(
        /^distributionUrl=.*$/m,
        `distributionUrl=https\\://services.gradle.org/distributions/gradle-${GRADLE_VERSION}-bin.zip`,
      );

      await fs.writeFile(wrapperPropertiesPath, nextContents);
      return config;
    },
  ]);
};
