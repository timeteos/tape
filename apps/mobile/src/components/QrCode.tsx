import { PixelRatio } from "react-native";
import Svg, { Path, Rect } from "react-native-svg";

/** The light border a scanner needs around the code, in modules. */
const QUIET = 4;

/**
 * A QR code from its modules (rows, dark ones true), at most `maxSize` wide.
 * Dark on white in both themes, each module a whole number of pixels.
 */
export default function QrCode({ modules, maxSize, label }: { modules: boolean[][]; maxSize: number; label: string }) {
  const count = modules.length + 2 * QUIET;
  const ratio = PixelRatio.get();
  const size = (Math.max(1, Math.floor((maxSize * ratio) / count)) * count) / ratio;
  const path = modules
    .flatMap((row, y) => row.map((dark, x) => (dark ? `M${x + QUIET} ${y + QUIET}h1v1h-1z` : "")))
    .join("");
  return (
    <Svg accessible accessibilityRole="image" accessibilityLabel={label}
      width={size} height={size} viewBox={`0 0 ${count} ${count}`}>
      <Rect width={count} height={count} fill="#FFFFFF" />
      <Path d={path} fill="#000000" />
    </Svg>
  );
}
