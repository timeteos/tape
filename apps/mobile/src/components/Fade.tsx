import { StyleSheet } from "react-native";
import Svg, { Defs, LinearGradient, Rect, Stop } from "react-native-svg";

import { useColors } from "./theme";

const STEPS = 16;

/**
 * The page's background fading in over what scrolls under a bar. It is clear
 * at `clear` and opaque at `opaque`, offsets down the box from 0 (top) to 1
 * (bottom), and flat beyond them. The opacity eases in and out
 * (smoothstep): a straight ramp shows a line where it starts and stops.
 * Fills its parent and takes no touch.
 */
export default function Fade({ id, clear, opaque }: { id: string; clear: number; opaque: number }) {
  const colors = useColors();
  const stops = Array.from({ length: STEPS + 1 }, (_, i) => {
    const t = i / STEPS;
    return { offset: clear + (opaque - clear) * t, opacity: t * t * (3 - 2 * t) };
  }).sort((a, b) => a.offset - b.offset);
  return (
    <Svg pointerEvents="none" style={StyleSheet.absoluteFill}>
      <Defs>
        <LinearGradient id={id} x1="0" y1="0" x2="0" y2="1">
          {stops.map(({ offset, opacity }) => (
            <Stop key={offset} offset={offset} stopColor={colors.background} stopOpacity={opacity} />
          ))}
        </LinearGradient>
      </Defs>
      <Rect width="100%" height="100%" fill={`url(#${id})`} />
    </Svg>
  );
}
