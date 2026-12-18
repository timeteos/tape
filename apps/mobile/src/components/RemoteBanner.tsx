import { useEffect, useState, useSyncExternalStore } from "react";
import { AccessibilityInfo, Platform, Pressable, StyleSheet, View } from "react-native";
import Animated, { useAnimatedStyle, useReducedMotion, useSharedValue, withTiming } from "react-native-reanimated";
import { useSafeAreaInsets } from "react-native-safe-area-context";
import { FullWindowOverlay } from "react-native-screens";
import { scheduleOnRN } from "react-native-worklets";
import { useSnapshotValue } from "@/src/tape/useAppSnapshot";
import SharedIcon from "./SharedIcon";
import { Text } from "./Text";
import { makeStyles, useColors } from "./theme";

const SHOWN_MS = 3000;
const FADE_MS = 200;

// The player the user last picked, a new object each time. Only a pick
// announces a remote player: not the session's start, a reconnection, or a
// return to this device.
type Pick = { device: string | null };
let picked: Pick | null = null;
const listeners = new Set<() => void>();
const subscribe = (listener: () => void) => {
  listeners.add(listener);
  return () => { listeners.delete(listener); };
};

function setPicked(pick: Pick | null) {
  picked = pick;
  listeners.forEach(listener => listener());
}

/** The player picker calls this as it selects `device` (`null`: this device). */
export function pickPlayer(device: string | null): Pick {
  const pick = { device };
  setPicked(pick);
  return pick;
}

/** The selection of `pick` failed: forgotten, unless another pick came since. */
export function forgetPick(pick: Pick) {
  if (picked === pick) setPicked(null);
}

/**
 * For 3 seconds once the user picks a remote player: "Showing <its name>'s
 * files", across the top under the status bar, over every screen. The marks
 * then show that device's files (its screen instead of ✓). A tap dismisses it.
 *
 * Mounted once, at the root. On iOS a presented screen (Now playing) covers
 * the root's views: the strip goes in an overlay mounted only while it shows,
 * which the window then puts above whatever is presented.
 */
export default function RemoteBanner() {
  const device = useSnapshotValue(s => s?.state === "home" ? s.app.remote.device : null);
  const pick = useSyncExternalStore(subscribe, () => picked);
  const name = useSnapshotValue(s => s?.state === "home"
    ? s.app.libraryInfo.devices.find(d => d.id === pick?.device)?.name ?? null : null);
  // The pick whose 3 seconds are over, or which a tap dismissed.
  const [done, setDone] = useState<Pick | null>(null);
  // Once the snapshot selects the device picked; gone as soon as another player is.
  const on = pick != null && pick.device != null && pick.device === device && pick !== done;
  // What it says while shown, kept as it fades out: by then the pick may be
  // this device, or another player not selected yet.
  const [text, setText] = useState("");
  const shownText = `Showing ${name ?? "Remote player"}'s files`;
  if (on && text !== shownText) setText(shownText);
  useEffect(() => {
    if (!on) return;
    AccessibilityInfo.announceForAccessibility(shownText);
    const timer = setTimeout(() => setDone(pick), SHOWN_MS);
    return () => clearTimeout(timer);
    // Counted from when the pick is selected; the name may come later.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [on, pick]);

  const reduced = useReducedMotion();
  const opacity = useSharedValue(0);
  const [mounted, setMounted] = useState(false);
  if (on && !mounted) setMounted(true);
  useEffect(() => {
    if (!mounted) return;
    const duration = reduced ? 0 : FADE_MS;
    opacity.set(withTiming(on ? 1 : 0, { duration }, finished => {
      "worklet";
      if (finished && !on) scheduleOnRN(setMounted, false);
    }));
  }, [on, mounted, reduced, opacity]);
  const fade = useAnimatedStyle(() => ({ opacity: opacity.get() }));
  const top = useSafeAreaInsets().top;
  const colors = useColors();
  const styles = useStyles();
  if (!mounted) return null;

  const strip = (
    <View pointerEvents="box-none" style={StyleSheet.absoluteFill}>
      <Animated.View style={[styles.strip, { top }, fade]}>
        <Pressable
          accessibilityRole="button"
          accessibilityLabel={text}
          accessibilityHint="Dismisses this notice"
          onPress={() => setDone(pick)}
          style={styles.press}
        >
          <SharedIcon name="monitor" size={16} color={colors.onAccent} />
          <Text numberOfLines={1} style={styles.text}>{text}</Text>
        </Pressable>
      </Animated.View>
    </View>
  );
  return Platform.OS === "ios" ? <FullWindowOverlay>{strip}</FullWindowOverlay> : strip;
}

const useStyles = makeStyles(colors => ({
  strip: { position: "absolute", left: 0, right: 0, backgroundColor: colors.accent, elevation: 8 },
  press: { flexDirection: "row", alignItems: "center", justifyContent: "center", gap: 8, minHeight: 36, paddingHorizontal: 16, paddingVertical: 8 },
  text: { flexShrink: 1, color: colors.onAccent, fontSize: 14, fontWeight: "600" },
}));
