import { errorAlert } from "@/src/components/BugReport";
import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { PanResponder, View, type AccessibilityActionEvent } from "react-native";
import { Text } from "./Text";

import type { PlayerVersion } from "tape-mobile-bridge";
import { tapeMobileClient } from "@/src/tape/client";
import { formatTime } from "@/src/tape/format";
import type { PlayerDto } from "@/src/tape/types";
import { errorMessage } from "@/src/tape/useAppSnapshot";
import { usePlayerPosition } from "@/src/tape/usePlayerPosition";
import { fonts, makeStyles } from "./theme";

const THUMB = 14;
/** What a screen reader's increment and decrement move by. */
const STEP_MS = 10_000;
/**
 * After a seek, the position shown stays put until Rust pushes a newer
 * snapshot, or this long at most.
 */
const SETTLE_MS = 600;

/** The playing track's seek bar, with its elapsed and remaining time. */
export default function SeekBar({ player, compact = false }: { player: PlayerDto; compact?: boolean }) {
  const styles = useStyles();
  const position = usePlayerPosition(player, 250);
  const duration = player.durationMs ?? 0;
  const enabled = duration > 0;
  const [width, setWidth] = useState(0);
  // The ratio under the finger while it drags, on the track occurrence it started on.
  const [drag, setDrag] = useState<{ ratio: number; version: PlayerVersion } | null>(
    null,
  );
  // Where the last seek went, until Rust's position follows: `at` is the
  // position snapshot the seek was made on.
  const [held, setHeld] = useState<{
    version: PlayerVersion;
    ms: number;
    at: number;
  } | null>(null);
  const settle = useRef<ReturnType<typeof setTimeout> | null>(null);
  // Which seek is the latest: the ones before it, or after unmount, do nothing.
  const seekId = useRef(0);
  const stopSettle = useCallback(() => {
    if (settle.current != null) clearTimeout(settle.current);
    settle.current = null;
  }, []);
  useEffect(
    () => () => {
      seekId.current += 1;
      stopSettle();
    },
    [stopSettle],
  );

  const positionAtMs = player.positionAtMs;
  const version = player.version;
  const seek = useCallback(
    (ms: number) => {
      const target = Math.max(0, Math.min(duration, Math.round(ms)));
      const id = ++seekId.current;
      stopSettle();
      setHeld({ version, ms: target, at: positionAtMs });
      tapeMobileClient.seekPlayback(version, target).then(
        () => {
          if (seekId.current !== id) return;
          // A newer snapshot releases it sooner; this is the fallback.
          settle.current = setTimeout(() => setHeld(null), SETTLE_MS);
        },
        (error) => {
          if (seekId.current !== id) return;
          setHeld(null);
          errorAlert("Tape", errorMessage(error));
        },
      );
    },
    [duration, version, positionAtMs, stopSettle],
  );

  // The gesture's handlers are made once: they read the latest values here.
  const latest = useRef({ width, duration, version, seek });
  useLayoutEffect(() => {
    latest.current = { width, duration, version, seek };
  });
  const startX = useRef(0);
  const dragVersion = useRef<PlayerVersion | null>(null);
  // The handlers only read the refs when a touch comes, never while rendering.
  // eslint-disable-next-line react-hooks/refs
  const [pan] = useState(() => {
    const ratio = (x: number) =>
      latest.current.width > 0
        ? Math.max(0, Math.min(1, x / latest.current.width))
        : 0;
    return PanResponder.create({
      onStartShouldSetPanResponder: () => latest.current.duration > 0,
      onMoveShouldSetPanResponder: () => latest.current.duration > 0,
      // The screen's own gestures do not take the bar's.
      onPanResponderTerminationRequest: () => false,
      onPanResponderGrant: (event) => {
        startX.current = event.nativeEvent.locationX;
        dragVersion.current = latest.current.version;
        setDrag({ ratio: ratio(startX.current), version: dragVersion.current });
      },
      onPanResponderMove: (_, gesture) => {
        // The track changed under the finger: the drag was for the old one.
        if (latest.current.version !== dragVersion.current || dragVersion.current == null) {
          setDrag(null);
          return;
        }
        setDrag({
          ratio: ratio(startX.current + gesture.dx),
          version: dragVersion.current,
        });
      },
      onPanResponderRelease: (_, gesture) => {
        setDrag(null);
        if (latest.current.version !== dragVersion.current) return;
        latest.current.seek(
          ratio(startX.current + gesture.dx) * latest.current.duration,
        );
      },
      onPanResponderTerminate: () => setDrag(null),
    });
  });

  const dragging = drag != null && drag.version === version;
  // The seek's target shows until a snapshot newer than the one it was made on.
  const holding =
    held != null && held.version === version && held.at === positionAtMs;
  const shown = Math.max(
    0,
    Math.min(
      enabled ? duration : position,
      dragging
        ? drag.ratio * duration
        : holding
          ? held.ms
          : position,
    ),
  );
  const ratio = enabled ? shown / duration : 0;
  const onAction = (event: AccessibilityActionEvent) => {
    if (!enabled) return;
    if (event.nativeEvent.actionName === "increment") seek(shown + STEP_MS);
    if (event.nativeEvent.actionName === "decrement") seek(shown - STEP_MS);
  };

  return (
    <View>
      <View
        {...pan.panHandlers}
        accessible
        accessibilityRole="adjustable"
        accessibilityLabel="Seek"
        accessibilityValue={{
          min: 0,
          max: 100,
          now: Math.round(ratio * 100),
          text: enabled
            ? `${formatTime(shown)} of ${formatTime(duration)}`
            : formatTime(shown),
        }}
        accessibilityActions={[{ name: "increment" }, { name: "decrement" }]}
        onAccessibilityAction={onAction}
        accessibilityState={{ disabled: !enabled }}
        hitSlop={compact ? { top: 8, bottom: 8 } : undefined}
        onLayout={(event) => setWidth(event.nativeEvent.layout.width)}
        style={[styles.touch, compact && styles.touchCompact]}
      >
        <View pointerEvents="none" style={styles.track}>
          <View style={[styles.fill, { width: `${ratio * 100}%` }]} />
        </View>
        {enabled && width > 0 && (
          <View
            pointerEvents="none"
            style={[
              styles.thumb,
              dragging && styles.thumbActive,
              { left: ratio * width - THUMB / 2 },
            ]}
          />
        )}
      </View>
      {/* The slider announces the position: the times are not read twice. */}
      <View
        accessibilityElementsHidden
        importantForAccessibility="no-hide-descendants"
        style={styles.times}
      >
        <Text style={styles.time}>{formatTime(shown)}</Text>
        <Text style={styles.time}>
          {enabled ? `-${formatTime(duration - shown)}` : ""}
        </Text>
      </View>
    </View>
  );
}

/** The slider's touch area, and the line of the times under it. */
const TOUCH_HEIGHT = 40;
const COMPACT_TOUCH_HEIGHT = 28;
const TIME_LINE = 16;
/** Its height, for Now playing to lay out around it. */
export const SEEK_HEIGHT = TOUCH_HEIGHT + TIME_LINE;
export const COMPACT_SEEK_HEIGHT = COMPACT_TOUCH_HEIGHT + TIME_LINE;
/** How far under its top the thumb shows: the rest of the touch area is empty. */
export const SEEK_INSET = (TOUCH_HEIGHT - THUMB) / 2;
export const COMPACT_SEEK_INSET = (COMPACT_TOUCH_HEIGHT - THUMB) / 2;

const useStyles = makeStyles((colors) => ({
  touch: { height: TOUCH_HEIGHT, justifyContent: "center" },
  touchCompact: { height: COMPACT_TOUCH_HEIGHT },
  track: {
    height: 4,
    borderRadius: 2,
    backgroundColor: colors.raised,
    overflow: "hidden",
  },
  fill: { height: 4, backgroundColor: colors.accent },
  thumb: {
    position: "absolute",
    width: THUMB,
    height: THUMB,
    borderRadius: THUMB / 2,
    backgroundColor: colors.text,
  },
  thumbActive: { transform: [{ scale: 1.35 }] },
  times: { flexDirection: "row", justifyContent: "space-between" },
  time: {
    color: colors.muted,
    fontSize: 12,
    lineHeight: TIME_LINE,
    fontFamily: fonts.mono,
    fontVariant: ["tabular-nums"],
  },
}));
