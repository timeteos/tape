import { useEffect, useRef, useState } from "react";
import { View } from "react-native";

import { tapeMobileClient } from "@/src/tape/client";
import type { DeviceDto, OutputVolume } from "@/src/tape/types";
import { act } from "./Downloads";
import SharedIcon from "./SharedIcon";
import { Text } from "./Text";
import { makeStyles, useColors } from "./theme";

const clamp = (n: number) => Math.min(100, Math.max(0, Math.round(n)));

/** One row per active desktop output. The parent keys it by session and
 * output, so a change of destination cancels any in-progress drag. */
export default function RemoteVolume({ device, session, output }: {
  device: DeviceDto; session: string; output: OutputVolume;
}) {
  const styles = useStyles();
  const colors = useColors();
  const width = useRef(0);
  const [drag, setDrag] = useState<number | null>(null);
  const [pending, setPending] = useState<number | null>(null);
  const actual = output.muted ? 0 : output.percent;
  const shown = drag ?? pending ?? actual;

  // Allow for the round trip and the next summary, then trust the desktop.
  useEffect(() => {
    if (pending == null) return;
    const timer = setTimeout(() => setPending(null), pending === actual ? 0 : 2500);
    return () => clearTimeout(timer);
  }, [pending, actual]);

  const commit = (percent: number) => {
    setDrag(null);
    setPending(percent);
    act(() => tapeMobileClient.dispatchLibrary({
      kind: "setRemoteVolume", device: device.id, session, output: output.id, percent,
    }));
  };
  const at = (x: number) => clamp(100 * x / width.current);
  const label = output.muted && pending == null && drag == null ? "Muted" : `${shown}%`;

  return (
    <View style={styles.group}>
      <Text style={styles.caption} numberOfLines={1}>{output.name}</Text>
      <View style={styles.row}>
        <SharedIcon name="playing" size={17} color={colors.secondary} />
        <View
          accessible accessibilityRole="adjustable"
          accessibilityLabel={`${device.name}, ${output.name} volume`}
          accessibilityValue={{ min: 0, max: 100, now: shown, text: label }}
          accessibilityActions={[{ name: "increment" }, { name: "decrement" }]}
          onAccessibilityAction={({ nativeEvent }) => {
            if (nativeEvent.actionName === "increment") commit(clamp(shown + 5));
            if (nativeEvent.actionName === "decrement") commit(clamp(shown - 5));
          }}
          style={styles.touch}
          onLayout={e => { width.current = e.nativeEvent.layout.width; }}
          onStartShouldSetResponder={() => width.current > 0}
          onResponderGrant={e => setDrag(at(e.nativeEvent.locationX))}
          onResponderMove={e => setDrag(at(e.nativeEvent.locationX))}
          onResponderTerminate={() => setDrag(null)}
          onResponderRelease={e => commit(at(e.nativeEvent.locationX))}
        >
          <View pointerEvents="none" style={styles.track}>
            <View style={[styles.fill, { width: `${shown}%` }]} />
            <View style={[styles.knob, { left: `${shown}%` }]} />
          </View>
        </View>
        <Text style={styles.value}>{label}</Text>
      </View>
    </View>
  );
}

const useStyles = makeStyles(colors => ({
  group: { marginLeft: 34, marginTop: 4 },
  caption: { color: colors.muted, fontSize: 13 },
  row: { flexDirection: "row", alignItems: "center", gap: 16 },
  touch: { flex: 1, height: 44, justifyContent: "center" },
  track: { height: 4, backgroundColor: colors.line, borderRadius: 2 },
  fill: { height: 4, backgroundColor: colors.accent, borderRadius: 2 },
  knob: { position: "absolute", top: -6, marginLeft: -8, width: 16, height: 16, borderRadius: 8, backgroundColor: colors.text },
  value: { width: 44, textAlign: "right", color: colors.secondary, fontSize: 13, fontVariant: ["tabular-nums"] },
}));
