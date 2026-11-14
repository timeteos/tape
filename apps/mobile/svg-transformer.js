// Bundle the canonical SVG source. Native rendering stays in react-native-svg.
// Desktop uses black as a mask; native SVG needs the actual tint.
const transformer = require("@expo/metro-config/babel-transformer");
module.exports.transform = (args) =>
  transformer.transform({
    ...args,
    src: args.filename.endsWith(".svg")
      ? `module.exports = ${JSON.stringify(
          args.src.replaceAll('"black"', '"currentColor"'),
        )};`
      : args.src,
  });
