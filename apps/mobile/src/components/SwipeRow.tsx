import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { Pressable, StyleSheet, View, type ViewStyle } from "react-native";
import * as Haptics from "expo-haptics";
import { GestureDetector, usePanGesture } from "react-native-gesture-handler";
import Animated, {
  Easing,
  cancelAnimation,
  useAnimatedStyle,
  useDerivedValue,
  useSharedValue,
  withSpring,
  withTiming,
  type AnimatedStyle,
  type SharedValue,
} from "react-native-reanimated";
import { scheduleOnRN } from "react-native-worklets";

import { act } from "./Downloads";
import SharedIcon, { type SharedIconName } from "./SharedIcon";
import { SWIPE_BACK_EDGE, useCanSwipeBack } from "@/src/navigation/PageStack";
import { tapeMobileClient } from "@/src/tape/client";
import { useQueueState } from "@/src/tape/useAppSnapshot";
import { makeStyles, useColors } from "./theme";

/** A button a swipe uncovers. */
export type SwipeAction = {
  label: string;
  icon: SharedIconName;
  color: string;
  onPress: () => void;
};

/** What a swipe to the right uncovers: nothing, one button, or two (the first next to the row). */
export type SwipeActions = readonly [] | readonly [SwipeAction] | readonly [SwipeAction, SwipeAction];

/** The width of an uncovered button. */
const ACTION_WIDTH = 72;
/** Past this share of the row, a swipe to the right runs its outer button once let go. */
const FULL_RATIO = 0.55;
/** Past this share of the row, or this fast (px/s) to the left, a swipe to the left removes it. */
const REMOVE_RATIO = 0.4;
const SWIPE_VELOCITY = 1000;
/** Light flick velocity (px/s), projection horizon (s), and minimum drag (px) to reveal buttons. */
const OPEN_VELOCITY = 300;
const PROJECTION_S = 0.16;
const OPEN_MIN_DRAG = 12;
/** Critically damped & clamped: crisp inertia without passing its place and coming back. */
const SETTLE = { stiffness: 360, damping: 38, mass: 1, overshootClamping: true };
const OUT_MS = 180;
const OUT_MIN_MS = 80;
const OUT_EASING = Easing.out(Easing.cubic);
const STRETCH_MS = 120;

/** Remaining slide-out duration (ms) proportional to distance left, or 1 ms if already at edge. */
function slideOutDuration(width: number, currentX: number) {
  "worklet";
  const remaining = Math.max(0, width + currentX);
  if (remaining < 2) return 1;
  return width > 0 ? Math.max(OUT_MIN_MS, Math.round(OUT_MS * (remaining / width))) : OUT_MS;
}

/** Finishes sliding the row off-screen with a smooth ease-out, then notifies JS. */
function runSlideOut(
  x: SharedValue<number>,
  width: number,
  from: string,
  onDone: (from: string) => void,
) {
  "worklet";
  const duration = slideOutDuration(width, x.get());
  x.set(
    withTiming(-width, { duration, easing: OUT_EASING }, (done) => {
      "worklet";
      if (done) scheduleOnRN(onDone, from);
    }),
  );
}
/** A removal the core has not answered: the row comes back. */
export const REMOVE_WAIT_MS = 2000;
const NONE: SwipeActions = [];
/** Leaves the screen's left edge free for `PageStack`'s swipe-back gesture. */
const BACK_EDGE_HIT_SLOP = { left: -SWIPE_BACK_EDGE } as const;
const FULL_HIT_SLOP = { left: 0 } as const;

/** How a swipe ends, once let go. */
const CLOSE = 0;
const OPEN_ACTIONS = 1;
const OPEN_REMOVE = 2;
const RUN_OUTER = 3;
const REMOVE = 4;

/** The row open on its buttons, if one is, and its list: opening another closes it. */
let openRow: { owner: object; list: string | undefined; close: () => void } | null = null;

/**
 * Closes the row open on its buttons if it is one of `list`'s: for a list
 * put away, or a tap elsewhere in it. Whether there was one.
 */
export function closeSwipedRow(list: string) {
  if (openRow?.list !== list) return false;
  openRow.close();
  return true;
}

/** The row a swipe removed, out of sight until its list answers. */
let removedRow: { owner: object; list: string | undefined; restore: () => void } | null = null;

/**
 * Puts `list`'s removed row back at once: the list changed, and the row now
 * shows another entry, even one that looks the same.
 */
export function restoreRemovedRow(list: string) {
  if (removedRow?.list === list) removedRow.restore();
}

/**
 * A row that slides under the finger. To the right it uncovers `actions`:
 * let go past half of them they stay, past `FULL_RATIO` the outer one runs.
 * To the left it uncovers Remove (`onRemove`): let go past half of it, it
 * stays; past `REMOVE_RATIO` the row slides out and is removed.
 *
 * A drag that starts on the row moves it, and the page's swipe back does not
 * take it (the row activates sooner), except along the left `SWIPE_BACK_EDGE`
 * while closed on a page that can swipe back. `resetKey` names what the row shows; a list that
 * reuses the row for another one, or new actions, put it back in place, and
 * what the swipe of the one before asked is dropped.
 */
export default function SwipeRow({
  actions = NONE,
  onRemove,
  resetKey,
  list,
  leftEdge = 0,
  children,
}: {
  actions?: SwipeActions;
  onRemove?: () => void;
  resetKey: string;
  /** The list the row is in, for `closeSwipedRow`. */
  list?: string;
  /** Width at the row's start left free for another gesture (such as a drag grip) while closed. */
  leftEdge?: number;
  children: ReactNode;
}) {
  const styles = useStyles();
  const canSwipeBack = useCanSwipeBack();
  const count = actions.length;
  const canRemove = onRemove != null;
  // The row as it is now: what it shows and what a swipe uncovers.
  const shape = `${resetKey}:${count}:${canRemove}`;
  const x = useSharedValue(0);
  const start = useSharedValue(0);
  const width = useSharedValue(0);
  // Past the point where letting go runs the outer button, or removes.
  const past = useSharedValue(0);
  const stretch = useSharedValue(0);
  const shown = useSharedValue(shape);
  const current = useRef(shape);
  const removeTimer = useRef<ReturnType<typeof setTimeout> | null>(null);
  const [open, setOpen] = useState(false);
  // Mount uncovered action buttons only once the user starts swiping this row.
  const [swiping, setSwiping] = useState(false);
  // What tells this row from the others, for `openRow`.
  const [owner] = useState(() => ({}));

  const settledClosed = useCallback(() => {
    setSwiping(false);
  }, []);
  const closed = useCallback(() => {
    setOpen(false);
    if (openRow?.owner === owner) openRow = null;
  }, [owner]);
  const close = useCallback(() => {
    closed();
    x.set(
      withSpring(0, SETTLE, (done) => {
        "worklet";
        if (done) scheduleOnRN(settledClosed);
      }),
    );
  }, [x, closed, settledClosed]);
  const opened = useCallback(() => {
    setOpen(true);
    openRow = { owner, list, close };
  }, [owner, list, close]);
  const claim = useCallback(() => {
    setSwiping(true);
    if (openRow != null && openRow.owner !== owner) openRow.close();
  }, [owner]);
  const tick = useCallback(() => {
    void Haptics.impactAsync(Haptics.ImpactFeedbackStyle.Light).catch(() => {});
  }, []);

  const restore = useCallback(() => {
    if (removeTimer.current != null) clearTimeout(removeTimer.current);
    removeTimer.current = null;
    if (removedRow?.owner === owner) removedRow = null;
    cancelAnimation(x);
    x.set(0);
    setSwiping(false);
  }, [owner, x]);
  const remove = useCallback(
    (from: string) => {
      if (from !== current.current) return;
      closed();
      onRemove?.();
      removedRow = { owner, list, restore };
      if (removeTimer.current != null) clearTimeout(removeTimer.current);
      removeTimer.current = setTimeout(() => {
        if (removedRow?.owner === owner) removedRow = null;
        x.set(
          withSpring(0, SETTLE, (done) => {
            "worklet";
            if (done) scheduleOnRN(settledClosed);
          }),
        );
      }, REMOVE_WAIT_MS);
    },
    [closed, onRemove, settledClosed, x, owner, list, restore],
  );
  // The row slides out, then goes (used when tapping the uncovered Remove button).
  const slideOut = useCallback(
    (from: string) => {
      if (from !== current.current) return;
      runSlideOut(x, width.get(), from, remove);
    },
    [x, width, remove],
  );
  const runOuter = useCallback(
    (from: string) => {
      if (from !== current.current) return;
      closed();
      actions[count - 1]?.onPress();
    },
    [closed, actions, count],
  );
  const ended = useCallback(
    (how: number, from: string) => {
      if (from !== current.current) return;
      if (how === OPEN_ACTIONS || how === OPEN_REMOVE) opened();
      else if (how === RUN_OUTER) runOuter(from);
      else if (how !== REMOVE) closed();
    },
    [opened, runOuter, closed],
  );

  // Another row in this place, or other buttons: back in place, at once.
  // Skip on initial mount: every shared value and state already starts reset.
  useEffect(() => {
    if (current.current === shape) {
      return () => {
        if (removeTimer.current != null) clearTimeout(removeTimer.current);
      };
    }
    current.current = shape;
    shown.set(shape);
    cancelAnimation(x);
    x.set(0);
    past.set(0);
    stretch.set(0);
    closed();
    setSwiping(false);
    return () => {
      if (removeTimer.current != null) clearTimeout(removeTimer.current);
    };
  }, [shape, shown, x, past, stretch, closed]);

  // Always on: with nothing to uncover the row stays, but a sideways drag is
  // never a tap on it.
  // Gone: it is no longer the open row, and what its last swipe asked is dropped.
  useEffect(
    () => () => {
      current.current = "";
      if (openRow?.owner === owner) openRow = null;
      if (removedRow?.owner === owner) removedRow = null;
    },
    [owner],
  );

  const reservedLeft = open ? 0 : Math.max(canSwipeBack ? SWIPE_BACK_EDGE : 0, leftEdge);
  const hitSlop = useMemo(
    () =>
      reservedLeft === 0
        ? FULL_HIT_SLOP
        : reservedLeft === SWIPE_BACK_EDGE
          ? BACK_EDGE_HIT_SLOP
          : { left: -reservedLeft },
    [reservedLeft],
  );

  const gesture = usePanGesture({
    activeOffsetX: [-10, 10],
    failOffsetY: [-12, 12],
    hitSlop,
    onActivate: () => {
      "worklet";
      cancelAnimation(x);
      start.set(x.get());
      scheduleOnRN(claim);
    },
    onUpdate: (event) => {
      "worklet";
      const w = width.get();
      const value = Math.min(count > 0 ? w : 0, Math.max(canRemove ? -w : 0, start.get() + event.translationX));
      x.set(value);
      const beyond = (count > 0 && value > w * FULL_RATIO) || (canRemove && value < -w * REMOVE_RATIO) ? 1 : 0;
      if (beyond !== past.get()) {
        past.set(beyond);
        stretch.set(withTiming(beyond, { duration: STRETCH_MS }));
        scheduleOnRN(tick);
      }
    },
    onDeactivate: (event) => {
      "worklet";
      const w = width.get();
      const value = x.get();
      const flung = event.velocityX;
      const actionsWidth = count * ACTION_WIDTH;
      const projected = value + flung * PROJECTION_S;
      past.set(0);
      stretch.set(withTiming(0, { duration: STRETCH_MS }));
      let how = CLOSE;
      if (event.canceled) how = CLOSE;
      else if (canRemove && (value < -w * REMOVE_RATIO || (value < -ACTION_WIDTH && flung < -SWIPE_VELOCITY))) how = REMOVE;
      else if (count > 0 && value > w * FULL_RATIO) how = RUN_OUTER;
      else if (
        count > 0 &&
        value > 0 &&
        flung > -SWIPE_VELOCITY &&
        (projected > actionsWidth / 2 || (value > OPEN_MIN_DRAG && flung > OPEN_VELOCITY))
      ) {
        how = OPEN_ACTIONS;
      } else if (
        canRemove &&
        value < 0 &&
        flung < SWIPE_VELOCITY &&
        (projected < -ACTION_WIDTH / 2 || (value < -OPEN_MIN_DRAG && flung < -OPEN_VELOCITY))
      ) {
        how = OPEN_REMOVE;
      }
      // The row moves at once with the finger's momentum; what follows waits for the JavaScript thread.
      const spring = { ...SETTLE, velocity: flung };
      const from = shown.get();
      if (how === OPEN_ACTIONS) x.set(withSpring(actionsWidth, spring));
      else if (how === OPEN_REMOVE) x.set(withSpring(-ACTION_WIDTH, spring));
      else if (how === REMOVE) runSlideOut(x, w, from, remove);
      else {
        x.set(
          withSpring(0, spring, (done) => {
            "worklet";
            if (done) scheduleOnRN(settledClosed);
          }),
        );
      }
      scheduleOnRN(ended, how, from);
    },
  });

  const rowStyle = useAnimatedStyle(() => ({ transform: [{ translateX: x.get() }] }));

  const showActions = swiping || open;
  return (
    <View onLayout={(event) => width.set(event.nativeEvent.layout.width)} style={styles.frame}>
      {showActions ? (
        <SwipeActionsLayer
          actions={actions}
          canRemove={canRemove}
          open={open}
          x={x}
          stretch={stretch}
          onClose={close}
          onRemove={() => slideOut(current.current)}
        />
      ) : null}
      <GestureDetector gesture={gesture}>
        <Animated.View style={[styles.row, rowStyle]}>
          {children}
          {/* Open, a tap on the row closes it, and plays nothing. */}
          {open ? (
            <Pressable accessibilityLabel="Close actions" onPress={close} style={StyleSheet.absoluteFill} />
          ) : null}
        </Animated.View>
      </GestureDetector>
    </View>
  );
}

/**
 * Uncovered swipe buttons and their animated styles: mounted only while a row
 * is swiped or open so idle rows pay no extra Reanimated subscriptions.
 */
function SwipeActionsLayer({
  actions,
  canRemove,
  open,
  x,
  stretch,
  onClose,
  onRemove,
}: {
  actions: SwipeActions;
  canRemove: boolean;
  open: boolean;
  x: SharedValue<number>;
  stretch: SharedValue<number>;
  onClose: () => void;
  onRemove: () => void;
}) {
  const colors = useColors();
  const count = actions.length;
  // Two buttons share what the row uncovers; past the full swipe the outer
  // one takes it all.
  const inner = useDerivedValue(() => (count > 1 ? (Math.max(0, x.get()) / 2) * (1 - stretch.get()) : 0));
  const outerStyle = useAnimatedStyle(() => ({ left: 0, width: Math.max(0, x.get()) - inner.get() }));
  const innerStyle = useAnimatedStyle(() => ({ left: Math.max(0, x.get()) - inner.get(), width: inner.get() }));
  const removeStyle = useAnimatedStyle(() => ({ right: 0, width: Math.max(0, -x.get()) }));
  const outer = count > 0 ? actions[count - 1] : null;
  const first = count > 1 ? actions[0] : null;
  return (
    <>
      {outer != null ? (
        <ActionButton action={outer} hidden={!open} style={outerStyle} onPress={() => { onClose(); outer.onPress(); }} />
      ) : null}
      {first != null ? (
        <ActionButton action={first} hidden={!open} style={innerStyle} onPress={() => { onClose(); first.onPress(); }} />
      ) : null}
      {canRemove ? (
        <ActionButton
          action={{ label: "Remove from tracklist", icon: "close", color: colors.error }}
          hidden={!open}
          // Its icon stays next to the row, however far it is pulled.
          atStart
          style={removeStyle}
          onPress={onRemove}
        />
      ) : null}
    </>
  );
}

/** An uncovered button: its color across what the row uncovers, its icon in white. */
function ActionButton({
  action,
  hidden,
  atStart = false,
  style,
  onPress,
}: {
  action: Omit<SwipeAction, "onPress">;
  /** Out of sight, it is out of reach of the screen reader (the row's menu has the same actions). */
  hidden: boolean;
  atStart?: boolean;
  style: AnimatedStyle<ViewStyle>;
  onPress: () => void;
}) {
  const styles = useStyles();
  return (
    <Animated.View
      accessibilityElementsHidden={hidden}
      importantForAccessibility={hidden ? "no-hide-descendants" : "auto"}
      style={[styles.action, { backgroundColor: action.color }, style]}
    >
      <Pressable
        accessibilityRole="button"
        accessibilityLabel={action.label}
        onPress={onPress}
        style={atStart ? styles.actionAtStart : styles.actionPress}
      >
        <SharedIcon name={action.icon} size={24} color="#FFFFFF" />
      </Pressable>
    </Animated.View>
  );
}

/** Play next: the purple of the system's music app. */
const PLAY_NEXT = "#8492F7";
/** Add to queue: its orange. */
const ADD_TO_QUEUE = "#F4A758";

/**
 * A track's row: a swipe to the right offers Play next, and Add to queue
 * while there is a queue (without one, adding to it is playing next). A full
 * swipe runs the outer one. Nothing is offered while nothing plays, or
 * `enabled` is off (picking, editing a tag, a track not on this phone).
 */
export function TrackSwipe({
  trackId,
  enabled,
  children,
}: {
  trackId: string;
  enabled: boolean;
  children: ReactNode;
}) {
  const queue = useQueueState();
  const actions = useMemo((): SwipeActions => {
    if (!enabled || queue === "none") return NONE;
    const queueTrack = (next: boolean) => {
      void Haptics.notificationAsync(Haptics.NotificationFeedbackType.Success).catch(() => {});
      act(() => tapeMobileClient.queueSource("track", trackId, next));
    };
    const playNext: SwipeAction = {
      label: "Play next",
      icon: "queue",
      color: PLAY_NEXT,
      onPress: () => queueTrack(true),
    };
    if (queue === "tracklist") return [playNext];
    const addToQueue: SwipeAction = {
      label: "Add to queue",
      icon: "queueLast",
      color: ADD_TO_QUEUE,
      onPress: () => queueTrack(false),
    };
    return [playNext, addToQueue];
  }, [enabled, queue, trackId]);
  if (!enabled || queue === "none") {
    return <>{children}</>;
  }
  return (
    <SwipeRow actions={actions} resetKey={trackId}>
      {children}
    </SwipeRow>
  );
}

const useStyles = makeStyles((colors) => ({
  frame: { overflow: "hidden" },
  row: { backgroundColor: colors.background },
  action: { position: "absolute", top: 0, bottom: 0, overflow: "hidden" },
  actionPress: { flex: 1, alignItems: "center", justifyContent: "center" },
  actionAtStart: { flex: 1, width: ACTION_WIDTH, alignItems: "center", justifyContent: "center" },
}));
