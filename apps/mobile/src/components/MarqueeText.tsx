import { useEffect, useState } from "react";
import { Pressable, StyleSheet, View, type StyleProp, type TextStyle } from "react-native";
import Animated, {
  cancelAnimation,
  Easing,
  useAnimatedStyle,
  useSharedValue,
  withDelay,
  withTiming,
} from "react-native-reanimated";
import { scheduleOnRN } from "react-native-worklets";

import { Text } from "./Text";

/** How fast the text goes by (points per second), and the room between its two copies. */
const SPEED = 40;
const GAP = 48;
/** How long it stays still before it goes. */
const LEAD_MS = 300;

/**
 * A line of text that never wraps nor changes size: cut with "…" where it
 * is too long, and a tap makes it go by once, from its start back to its
 * start, followed by a copy of itself.
 */
export default function MarqueeText({
  text: given,
  lineHeight,
  style,
}: {
  text: string;
  /** The line's height: the text's, which the line keeps whatever it does. */
  lineHeight: number;
  style: StyleProp<TextStyle>;
}) {
  // On one line, whatever it holds.
  const text = given.replace(/\s+/g, " ");
  // The text's width on one line, and the line's.
  const [natural, setNatural] = useState(0);
  const [room, setRoom] = useState(0);
  const [running, setRunning] = useState(false);
  const x = useSharedValue(0);
  const overflows = natural > room + 1 && room > 0;

  // Another text, or other widths (the line's, the font's size): still, at
  // its start; the next tap goes by the new width.
  useEffect(() => {
    cancelAnimation(x);
    x.set(0);
    // eslint-disable-next-line react-hooks/set-state-in-effect
    setRunning(false);
  }, [text, natural, room, x]);

  const run = () => {
    if (!overflows || running) return;
    setRunning(true);
    const distance = natural + GAP;
    x.set(0);
    x.set(
      withDelay(
        LEAD_MS,
        withTiming(-distance, { duration: (distance / SPEED) * 1000, easing: Easing.linear }, (done) => {
          "worklet";
          if (done) scheduleOnRN(setRunning, false);
        }),
      ),
    );
  };
  const slide = useAnimatedStyle(() => ({ transform: [{ translateX: x.get() }] }));

  return (
    <Pressable
      accessibilityRole="text"
      accessibilityLabel={text}
      onPress={run}
      onLayout={(event) => setRoom(event.nativeEvent.layout.width)}
      style={[styles.line, { height: lineHeight }]}
    >
      {running ? (
        <Animated.View style={[styles.track, slide]}>
          <Text numberOfLines={1} style={style}>{text}</Text>
          <View style={styles.gap} />
          <Text numberOfLines={1} style={style}>{text}</Text>
        </Animated.View>
      ) : (
        <Text numberOfLines={1} style={style}>
          {text}
        </Text>
      )}
      {/* Its width on one line, unseen. */}
      <View
        pointerEvents="none"
        accessibilityElementsHidden
        importantForAccessibility="no-hide-descendants"
        style={styles.measure}
      >
        <Text
          numberOfLines={1}
          style={style}
          onTextLayout={(event) => setNatural(event.nativeEvent.lines[0]?.width ?? 0)}
        >
          {text}
        </Text>
      </View>
    </Pressable>
  );
}

const styles = StyleSheet.create({
  line: { overflow: "hidden", justifyContent: "center" },
  // Wide enough for the text and its copy on one line.
  track: { flexDirection: "row", width: 10000 },
  gap: { width: GAP },
  measure: { position: "absolute", top: 0, left: 0, width: 10000, opacity: 0, flexDirection: "row" },
});
