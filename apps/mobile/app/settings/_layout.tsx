import { Stack, useNavigation, useRouter } from "expo-router";
import { useCallback, useEffect, useState } from "react";
import { Platform, Pressable, StyleSheet, useWindowDimensions, View } from "react-native";
import { GestureDetector, usePanGesture } from "react-native-gesture-handler";
import Animated, {
  cancelAnimation,
  Easing,
  interpolate,
  useAnimatedStyle,
  useSharedValue,
  withSpring,
  withTiming,
} from "react-native-reanimated";
import { useSafeAreaInsets } from "react-native-safe-area-context";
import { scheduleOnRN } from "react-native-worklets";

import { SettingsSheetContext, type SettingsSheet } from "@/src/components/SettingsSheet";
import { makeStyles } from "@/src/components/theme";

/**
 * Settings, presented from the bottom over the tabs. Its own pages (library,
 * listening, storage) push inside the sheet; a link to one of them opens the
 * sheet on Settings with that page over it.
 */
export const unstable_settings = { initialRouteName: "index" };

/** Where the sheet is: 0 out of the screen, 1 at two thirds, 2 the whole screen. */
const HIDDEN = 0;
const HALF = 1;
const FULL = 2;
/** The share of the screen the sheet leaves above it at first. */
const HALF_TOP = 0.35;
/** How far a pull goes (px), or how fast (px/s), to change the sheet's place. */
const PULL = 80;
const PULL_VELOCITY = 800;
/** Past the top of its content, a pull down this far (px) lowers the sheet. */
const OVERSCROLL = 70;
const SPRING = { damping: 30, stiffness: 300, mass: 0.8 };
/** The strip of the grab handle, folded away once the sheet is full. */
const HANDLE_HEIGHT = 18;

/**
 * The settings sheet: it rises to two thirds of the screen over the app
 * dimmed, and to the whole screen once its content is scrolled or it is
 * pulled up; there it is a page of its own, its background under the status
 * bar. Pulled down, or a tap on the app around it, it goes.
 */
export default function SettingsLayout() {
  const styles = useStyles();
  const router = useRouter();
  // The Settings route in the root stack: leaving it leaves Settings, whatever
  // page of it shows (the router's back would only pop that page).
  const navigation = useNavigation();
  const insets = useSafeAreaInsets();
  const { height } = useWindowDimensions();
  const place = useSharedValue(HIDDEN);
  const start = useSharedValue(HALF);
  const [full, setFull] = useState(false);

  const leave = useCallback(() => {
    if (navigation.canGoBack()) navigation.goBack();
    else router.replace("/(tabs)");
  }, [navigation, router]);
  const moveTo = useCallback(
    (target: number) => {
      if (target === HIDDEN) {
        place.set(
          withTiming(HIDDEN, { duration: 220, easing: Easing.in(Easing.quad) }, (finished) => {
            "worklet";
            if (finished) scheduleOnRN(leave);
          }),
        );
        return;
      }
      setFull(target === FULL);
      place.set(withSpring(target, SPRING));
    },
    [place, leave],
  );
  const close = useCallback(() => moveTo(HIDDEN), [moveTo]);

  // It rises as it opens.
  useEffect(() => {
    place.set(withSpring(HALF, SPRING));
  }, [place]);

  // A modal has the whole window on iOS: the full sheet's content clears the
  // status bar it is under. On Android it is laid out under the app's band
  // of the status bar, which has the sheet's color (as `NowPlaying` does).
  const statusBar = Platform.OS === "ios" ? insets.top : 0;
  const toY = (value: number) => {
    "worklet";
    return interpolate(value, [HIDDEN, HALF, FULL], [height, height * HALF_TOP, 0]);
  };

  const pull = usePanGesture({
    activeOffsetY: [-8, 8],
    onActivate: () => {
      "worklet";
      // Taken from a spring on its way: from where it is, and from its size
      // the nearest (two thirds, or the whole screen) once let go.
      cancelAnimation(place);
      start.set(place.get());
    },
    onUpdate: (event) => {
      "worklet";
      const y = Math.min(height, Math.max(0, toY(start.get()) + event.translationY));
      place.set(interpolate(y, [height, height * HALF_TOP, 0], [HIDDEN, HALF, FULL]));
    },
    onDeactivate: (event) => {
      "worklet";
      const from = start.get() > (HALF + FULL) / 2 ? FULL : HALF;
      const down = event.translationY > PULL || event.velocityY > PULL_VELOCITY;
      const up = event.translationY < -PULL || event.velocityY < -PULL_VELOCITY;
      scheduleOnRN(moveTo, down ? (from === FULL ? HALF : HIDDEN) : up ? FULL : from);
    },
  });

  const scroll: SettingsSheet["scroll"] = {
    scrollEventThrottle: 16,
    onScroll: (event) => {
      if (!full && event.nativeEvent.contentOffset.y > 4) moveTo(FULL);
    },
    onScrollEndDrag: (event) => {
      if (event.nativeEvent.contentOffset.y < -OVERSCROLL) moveTo(full ? HALF : HIDDEN);
    },
  };

  const dimStyle = useAnimatedStyle(() => ({ opacity: Math.min(place.get(), HALF) }));
  const sheetStyle = useAnimatedStyle(() => {
    const value = place.get();
    return {
      transform: [{ translateY: toY(value) }],
      // A page of its own once full: square corners, its top under the status bar.
      borderTopLeftRadius: interpolate(value, [HALF, FULL], [16, 0], "clamp"),
      borderTopRightRadius: interpolate(value, [HALF, FULL], [16, 0], "clamp"),
      paddingTop: interpolate(value, [HALF, FULL], [0, statusBar], "clamp"),
    };
  });
  // A full page has no handle to show: its strip folds away.
  const handleStyle = useAnimatedStyle(() => ({
    height: interpolate(place.get(), [HALF, FULL], [HANDLE_HEIGHT, 0], "clamp"),
    opacity: interpolate(place.get(), [HALF, FULL], [1, 0], "clamp"),
  }));

  return (
    <SettingsSheetContext value={{ scroll, close }}>
      <View style={StyleSheet.absoluteFill}>
        <Animated.View style={[StyleSheet.absoluteFill, styles.dim, dimStyle]}>
          <Pressable accessibilityRole="button" accessibilityLabel="Close Settings" style={StyleSheet.absoluteFill} onPress={close} />
        </Animated.View>
        <Animated.View style={[styles.sheet, { height }, sheetStyle]}>
          <GestureDetector gesture={pull}>
            <Animated.View style={[styles.handle, handleStyle]}>
              <View style={styles.grabber} />
            </Animated.View>
          </GestureDetector>
          <View style={styles.pages}>
            <Stack screenOptions={{ headerShown: false }} />
          </View>
        </Animated.View>
      </View>
    </SettingsSheetContext>
  );
}

const useStyles = makeStyles((colors) => ({
  dim: { backgroundColor: colors.scrim },
  sheet: {
    position: "absolute",
    left: 0,
    right: 0,
    top: 0,
    backgroundColor: colors.background,
    overflow: "hidden",
  },
  // The strip that pulls the sheet up and down.
  handle: { alignItems: "center", justifyContent: "center", overflow: "hidden" },
  grabber: { backgroundColor: colors.lineStrong, borderRadius: 2, height: 4, width: 36 },
  pages: { flex: 1 },
}));
