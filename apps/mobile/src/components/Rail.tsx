import { useMemo, useState } from "react";
import { StyleSheet, View } from "react-native";
import { Text } from "./Text";
import {
  GestureDetector,
  useCompetingGestures,
  usePanGesture,
  useTapGesture,
} from "react-native-gesture-handler";
import * as Haptics from "expo-haptics";
import Animated, {
  useAnimatedReaction,
  useAnimatedStyle,
  useDerivedValue,
  useSharedValue,
  type SharedValue,
} from "react-native-reanimated";
import { scheduleOnRN } from "react-native-worklets";
import type { RailDto, RailSideDto } from "@/src/tape/types";
import { makeStyles, useColors } from "./theme";

/**
 * The width of the touch area that lists leave free at the rail's edge.
 */
export const RAIL_WIDTH = 32;
export const railPadding = {
  left: { paddingLeft: RAIL_WIDTH },
  right: { paddingRight: RAIL_WIDTH },
};
const TICK_HEIGHT = 2;
const TICK_WIDTH = 8;
const CURRENT_TICK_WIDTH = 14;
/** How much wider the tick under the finger gets. */
const MAX_GROWTH = 18;
/** The ticks this far (in ticks) from the finger, and farther, do not grow. */
const SPREAD = 3;
/** The share of the room the rail takes: as on the desktop, centered. */
const HEIGHT_SHARE = 0.8;
/** The rail is not seen while its length is under this, and is whole from twice it: it grows as the top of the Library scrolls away. */
const MIN_LENGTH = 48;
const CARD_HEIGHT = 32;
const CARD_MAX_WIDTH = 240;

/** How much a tick grows, from 1 under the finger to 0 at `SPREAD` ticks from it, smoothly. */
function magnification(distance: number) {
  "worklet";
  const d = Math.abs(distance);
  return d >= SPREAD ? 0 : (1 + Math.cos((Math.PI * d) / SPREAD)) / 2;
}

/**
 * The rail of a listing (ADR 0012), on its chosen edge: ticks
 * along the listing, tick `i` standing for row `i * step`, at that row's share
 * of the rail's height. The tick of the first row on screen is drawn larger.
 * A finger on the rail grows the ticks near it and shows a card with the label
 * of the nearest one; pressing and dragging puts that tick's row at the top of
 * the list. Not drawn when the list does not scroll, and faded in as the top
 * of the Library leaves it room.
 *
 * The rail takes its share of the list's part that shows: under the top of the
 * Library, which scrolls away, so the rail grows with it. While a finger is on
 * the rail it keeps its place, so that the ticks do not slide under the finger.
 *
 * Place it over the list, in a view as large as the list (`viewport` high). The
 * list's rows are `rowHeight` high, `columns` to a line, from `top` (where the
 * first row is in the list's content) to `bottom` from its end. The rail lives
 * under `inset`, the part of the list the top of the Library covers, of which
 *
 * A tap puts the nearest tick's row at the top. A drag along the rail does so
 * continuously, but only once it is vertical: a swipe that starts on the rail
 * and goes sideways belongs to the pager (or the system's back gesture), and
 * moves nothing here.
 */
export default function Rail({
  rail,
  side,
  total,
  scrollY,
  top,
  rowHeight,
  columns,
  bottom,
  inset,
  viewport,
  onScrollTo,
}: {
  rail: RailDto;
  side: RailSideDto;
  /** The rows of the listing. */
  total: number;
  /** The list's scroll offset. */
  scrollY: SharedValue<number>;
  top: number;
  rowHeight: number;
  columns: number;
  bottom: number;
  inset: number;
  /** What stays over the top of the list when it is scrolled: the first row is the one under it. */
  /** The height of the list. */
  viewport: number;
  /** Puts `offset` at the top of the list. */
  onScrollTo: (offset: number) => void;
  /** Told when a drag along the rail starts and ends. */
}) {
  const colors = useColors();
  const styles = useStyles();
  const height = viewport;
  const [touched, setTouched] = useState<number | null>(null);
  const [touching, setTouching] = useState(false);
  const pointer = useSharedValue(-1);
  const lastTick = useSharedValue(-1);

  const step = Math.max(rail.step, 1);
  const ticks = rail.ticks.length;
  const contentHeight = top + Math.ceil(total / columns) * rowHeight + bottom;
  // Not whether the top of the Library leaves room now: a tall one (a tag's
  // picture and description) covers the list until it scrolls away.
  const scrolls =
    height > 0 && contentHeight > height && ticks > 0 && total > 0;

  // Where the rail is: its share of the list under what covers it now.
  const placeOf = (offset: number) => {
    "worklet";
    const over = inset - Math.min(Math.max(offset, 0), inset);
    const room = Math.max(height - over, 0);
    const length = room * HEIGHT_SHARE;
    return { top: over + (room - length) / 2, length };
  };
  const place = useSharedValue(placeOf(0));
  const held = useSharedValue(false);
  useAnimatedReaction(
    () => placeOf(scrollY.get()),
    (next) => {
      if (!held.get()) place.set(next);
    },
  );

  // Whether the rail is long enough to be seen: until then it takes no touch,
  // so that a swipe there goes to the list under it.
  const [visible, setVisible] = useState(() => placeOf(0).length >= MIN_LENGTH);
  useAnimatedReaction(
    () => place.get().length >= MIN_LENGTH,
    (now, before) => {
      if (now !== before) scheduleOnRN(setVisible, now);
    },
  );

  // The tick of the first row on screen.
  const current = useDerivedValue(() => {
    const line = Math.max(0, Math.floor((scrollY.get() - top) / rowHeight));
    return Math.min(Math.floor((line * columns) / step), ticks - 1);
  });

  const scrollToTick = (tick: number) => {
    // The first tick is the top of the list. Another's row goes just under
    // what covers the top, not under it.
    const offset =
      tick === 0 ? 0 : top + Math.floor((tick * step) / columns) * rowHeight;
    onScrollTo(Math.max(0, Math.min(offset, contentHeight - height)));
  };
  const beginTouch = () => setTouching(true);
  const select = (tick: number) => {
    setTouched(tick);
    scrollToTick(tick);
    void Haptics.selectionAsync().catch(() => {});
  };
  const release = () => {
    setTouching(false);
    setTouched(null);
  };
  // The finger at `y`: the ticks near it grow; `jump` goes to the nearest tick.
  const touch = (y: number, jump: boolean) => {
    "worklet";
    const length = place.get().length;
    // Not seen yet (the top of the Library still covers the list): not touched.
    if (length < MIN_LENGTH) return;
    if (!held.get()) {
      held.set(true);
      scheduleOnRN(beginTouch);
    }
    const clamped = Math.min(Math.max(y, 0), length);
    pointer.set(clamped);
    if (!jump) return;
    const row = (clamped / Math.max(length, 1)) * total;
    const tick = Math.min(Math.round(row / step), ticks - 1);
    if (tick !== lastTick.get()) {
      lastTick.set(tick);
      scheduleOnRN(select, tick);
    }
  };
  const end = () => {
    "worklet";
    held.set(false);
    place.set(placeOf(scrollY.get()));
    pointer.set(-1);
    lastTick.set(-1);
    scheduleOnRN(release);
  };
  const pan = usePanGesture({
    enabled: visible,
    activeOffsetY: [-4, 4],
    failOffsetX: [-12, 12],
    onBegin: (event) => {
      "worklet";
      touch(event.y, false);
    },
    onActivate: (event) => {
      "worklet";
      touch(event.y, true);
    },
    onUpdate: (event) => {
      "worklet";
      touch(event.y, true);
    },
    onFinalize: () => {
      "worklet";
      end();
    },
  });
  const tap = useTapGesture({
    enabled: visible,
    maxDistance: 10,
    onBegin: (event) => {
      "worklet";
      touch(event.y, false);
    },
    onActivate: (event) => {
      "worklet";
      touch(event.y, true);
    },
    onFinalize: () => {
      "worklet";
      end();
    },
  });
  const gesture = useCompetingGestures(pan, tap);

  const label = touched == null ? null : rail.ticks[touched];
  const railStyle = useAnimatedStyle(() => {
    const { top, length } = place.get();
    return {
      top,
      height: length,
      opacity: Math.min(Math.max((length - MIN_LENGTH) / MIN_LENGTH, 0), 1),
    };
  });
  // The card beside the touched tick: its share of the rail.
  const touchedShare = touched == null ? 0 : (touched * step) / total;
  const cardStyle = useAnimatedStyle(() => ({
    top: place.get().length * touchedShare - CARD_HEIGHT / 2,
  }));
  // One animated tick tracks the current row without mounting 64 worklets.
  const currentTickStyle = useAnimatedStyle(() => {
    const idx = current.get();
    const y = place.get().length * ((idx * step) / Math.max(total, 1));
    return {
      top: y - TICK_HEIGHT / 2,
      width: CURRENT_TICK_WIDTH,
      backgroundColor: colors.secondary,
    };
  });
  const staticTicks = useMemo(
    () =>
      rail.ticks.map((_, i) => (
        <View
          key={i}
          pointerEvents="none"
          style={[
            styles.tick,
            styles.staticTick,
            {
              [side]: 4,
              top: `${((i * step) / Math.max(total, 1)) * 100}%`,
              backgroundColor: colors.faint,
            },
          ]}
        />
      )),
    [rail.ticks, step, total, side, styles.tick, styles.staticTick, colors.faint],
  );
  return (
    <View pointerEvents="box-none" style={StyleSheet.absoluteFill}>
      {scrolls && (
        <GestureDetector gesture={gesture}>
          <Animated.View
            accessibilityElementsHidden
            importantForAccessibility="no-hide-descendants"
            pointerEvents={visible ? "auto" : "none"}
            style={[styles.rail, { [side]: 0 }, railStyle]}
          >
            {touching
              ? rail.ticks.map((_, i) => (
                  <Tick
                    key={i}
                    index={i}
                    side={side}
                    share={(i * step) / total}
                    spacingShare={step / total}
                    place={place}
                    pointer={pointer}
                    current={current}
                  />
                ))
              : (
                  <>
                    {staticTicks}
                    <Animated.View
                      pointerEvents="none"
                      style={[styles.tick, { [side]: 4 }, currentTickStyle]}
                    />
                  </>
                )}
            {label != null && touched != null && (
              <Animated.View
                pointerEvents="none"
                style={[
                  styles.cardBox,
                  { [side]: RAIL_WIDTH + 6, alignItems: side === "left" ? "flex-start" : "flex-end" },
                  cardStyle,
                ]}
              >
                <View style={styles.card}>
                  <Text numberOfLines={1} style={styles.cardText}>
                    {label}
                  </Text>
                </View>
              </Animated.View>
            )}
          </Animated.View>
        </GestureDetector>
      )}
    </View>
  );
}

/** A tick, at `share` of the rail's length; ticks are `spacingShare` of it apart. */
function Tick({
  index,
  side,
  share,
  spacingShare,
  place,
  pointer,
  current,
}: {
  index: number;
  side: RailSideDto;
  share: number;
  spacingShare: number;
  place: SharedValue<{ top: number; length: number }>;
  pointer: SharedValue<number>;
  current: SharedValue<number>;
}) {
  const colors = useColors();
  const styles = useStyles();
  const style = useAnimatedStyle(() => {
    const length = place.get().length;
    const y = length * share;
    const spacing = length * spacingShare;
    const isCurrent = current.get() === index;
    const finger = pointer.get();
    const growth = finger < 0 || spacing <= 0 ? 0 : magnification((y - finger) / spacing);
    return {
      top: y - TICK_HEIGHT / 2,
      width: (isCurrent ? CURRENT_TICK_WIDTH : TICK_WIDTH) + MAX_GROWTH * growth,
      backgroundColor: isCurrent ? colors.secondary : colors.faint,
    };
  });
  return <Animated.View pointerEvents="none" style={[styles.tick, { [side]: 4 }, style]} />;
}

const useStyles = makeStyles((colors) => ({
  rail: { position: "absolute", width: RAIL_WIDTH },
  tick: {
    position: "absolute",
    height: TICK_HEIGHT,
    borderRadius: TICK_HEIGHT / 2,
  },
  staticTick: {
    width: TICK_WIDTH,
    marginTop: -TICK_HEIGHT / 2,
  },
  // As wide as its label, up to the box it is in, beside the rail.
  cardBox: {
    position: "absolute",
    width: CARD_MAX_WIDTH,
    height: CARD_HEIGHT,
    justifyContent: "center",
  },
  card: {
    maxWidth: "100%",
    paddingHorizontal: 12,
    paddingVertical: 6,
    borderRadius: 10,
    borderWidth: 1,
    borderColor: colors.line,
    backgroundColor: colors.raised,
  },
  cardText: { color: colors.text, fontSize: 14 },
}));
