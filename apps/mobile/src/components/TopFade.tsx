import type { ReactNode } from "react";
import { StyleSheet, View, type NativeScrollEvent, type NativeSyntheticEvent } from "react-native";
import Animated, { useAnimatedStyle, useSharedValue, type SharedValue } from "react-native-reanimated";

import Fade from "./Fade";

const HEIGHT = 24;

/**
 * What scrolls under a screen's header fades out over its last 24 dp. Place it
 * over the list, in a view that starts under the header. It comes in with the
 * first 24 dp scrolled: at the top of the list, the first row is clear.
 */
export default function TopFade({ offset }: { offset: SharedValue<number> }) {
  const style = useAnimatedStyle(() => ({ opacity: Math.min(Math.max(offset.get() / HEIGHT, 0), 1) }));
  return (
    <Animated.View pointerEvents="none" style={[styles.fade, style]}>
      <Fade id="topFade" clear={1} opaque={0} />
    </Animated.View>
  );
}

type OnScroll = (event: NativeSyntheticEvent<NativeScrollEvent>) => void;

/** A list that fills the screen under its header, with its `TopFade`: give the list the `onScroll` received. */
export function TopFaded({ children }: { children: (onScroll: OnScroll) => ReactNode }) {
  const offset = useSharedValue(0);
  return (
    <View style={styles.fill}>
      {children((event) => offset.set(event.nativeEvent.contentOffset.y))}
      <TopFade offset={offset} />
    </View>
  );
}

const styles = StyleSheet.create({
  fill: { flex: 1 },
  fade: { position: "absolute", left: 0, right: 0, top: 0, height: HEIGHT },
});
