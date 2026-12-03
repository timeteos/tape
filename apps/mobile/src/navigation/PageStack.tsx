import React, {
  createContext,
  useContext,
  useEffect,
  useLayoutEffect,
  useCallback,
  useMemo,
  useState,
  type ReactElement,
  type ReactNode,
} from "react";
import { StyleSheet, useWindowDimensions, View } from "react-native";
import { GestureDetector, usePanGesture } from "react-native-gesture-handler";
import Animated, {
  cancelAnimation,
  Easing,
  useAnimatedStyle,
  useSharedValue,
  withSpring,
  withTiming,
  type SharedValue,
} from "react-native-reanimated";
import { scheduleOnRN } from "react-native-worklets";
import { Freeze } from "react-freeze";

import { useColors } from "@/src/components/theme";

/** How long a page takes to come in, and to go. */
const OPEN_MS = 320;
const CLOSE_MS = 260;
const MIN_CLOSE_MS = 120;
/** The longest a page waits for its content before it slides in anyway. */
const READY_WAIT_MS = 250;
/** How far the screen under a page moves aside, as a share of the width. */
const UNDER_SHIFT = 0.28;
/** How dark the screen under a page gets. */
const UNDER_DIM = 0.25;
/** Past this share of the width, or this speed (px/s), a swipe goes back. */
const BACK_RATIO = 0.33;
const BACK_VELOCITY = 600;
/** Critically damped & clamped spring when a back-swipe is released without closing. */
const BACK_CANCEL_SPRING = { damping: 34, stiffness: 300, mass: 1, overshootClamping: true };
/** The strip at the screen's left edge a swipe back starts on, as the system's. */
export const BACK_EDGE = 24;

const ROOT_KEY = "root";

/** A page of the stack: what `PageStack` draws over the root. */
export type StackItem = { key: string; node: ReactNode };

type Layer = {
  /** Whether a page is over this one (or this one is leaving). */
  covered: boolean;
  /** The page has what it shows: it may slide in. */
  markReady: () => void;
  setSwipeBack: (enabled: boolean) => void;
};

const LayerContext = createContext<Layer | null>(null);

/**
 * Called by a page with whether it has its content. It slides in once it
 * has, so that what it shows is laid out before it moves, not while; a page
 * that never says so slides in after a short wait.
 */
export function usePageReady(ready: boolean) {
  const layer = useContext(LayerContext);
  useEffect(() => {
    if (ready) layer?.markReady();
  }, [layer, ready]);
}

/** Whether a page is over the page that asks, or it is leaving: it is not the one on screen. */
export function usePageCovered(): boolean {
  return useContext(LayerContext)?.covered ?? false;
}

/** `false`: the page does not go back with a swipe (a tag being edited). */
export function usePageSwipeBack(enabled: boolean) {
  const layer = useContext(LayerContext);
  useEffect(() => {
    layer?.setSwipeBack(enabled);
  }, [layer, enabled]);
}

/**
 * A root and the pages opened over it, drawn as flat siblings keyed by their
 * entries: a push or a pop never remounts a screen under it. The page on top
 * comes in from the right once it has its content, while the one under it
 * moves a little to the left and darkens; closing does the opposite. A swipe
 * to the right from the screen's left edge takes the top page back with the
 * finger: past a third of the width, or quick enough, it calls `onBack`.
 *
 * A page that closes stays drawn as it last was until it is out. When several
 * go at once (back to the root), only the top one slides out.
 *
 * Screens deeper than the one under the top are frozen (`react-freeze`: they
 * are not rendered again, whatever changes under them, until they come up
 * under the top; their views and scroll positions are kept). The one directly
 * under the top is never frozen: a swipe or a Back can uncover it at any time,
 * and it has to be drawn then.
 */
export default function PageStack({
  root,
  items,
  onBack,
}: {
  root: ReactNode;
  /** The pages, from the bottom. */
  items: StackItem[];
  /** The page `key` goes back (by its swipe): close it. */
  onBack: (key: string) => void;
}) {
  const { width } = useWindowDimensions();
  const n = items.length;
  // Where the stack is: 0 is the root alone, `n` the page on top fully in.
  // A layer of index `i` is in once the position reaches `i`.
  const pos = useSharedValue(n);
  const dragging = useSharedValue(false);
  const [ready, setReady] = useState<ReadonlySet<string>>(() => new Set(items.map((item) => item.key)));
  const [noSwipe, setNoSwipe] = useState<ReadonlySet<string>>(() => new Set());

  // The page that closes, drawn over the others until it is out.
  const signature = items.map((item) => item.key).join("|");
  const [known, setKnown] = useState({ signature, items });
  const [closing, setClosing] = useState<StackItem | null>(null);
  if (known.signature !== signature) {
    setKnown({ signature, items });
    // Only the pages there are can be ready.
    setReady((current) => new Set(items.map((item) => item.key).filter((key) => current.has(key))));
    const before = known.items[known.items.length - 1];
    if (items.some((item) => !known.items.some((old) => old.key === item.key))) {
      // A page opened: a closing one does not wait.
      if (closing != null) setClosing(null);
    } else if (before != null && !items.some((item) => item.key === before.key)) {
      setClosing(before);
    }
  }

  const topKey = n > 0 ? items[n - 1].key : ROOT_KEY;
  const topReady = n === 0 || ready.has(topKey);

  const markReady = useCallback(
    (key: string) => setReady((current) => (current.has(key) ? current : new Set(current).add(key))),
    [],
  );
  const setSwipeBack = useCallback(
    (key: string, enabled: boolean) =>
      setNoSwipe((current) => (current.has(key) !== enabled ? current : toggled(current, key))),
    [],
  );

  // A page waits for its content, but not for long.
  useEffect(() => {
    if (n === 0 || topReady) return;
    const timer = setTimeout(() => setReady((current) => new Set(current).add(topKey)), READY_WAIT_MS);
    return () => clearTimeout(timer);
  }, [n, topKey, topReady]);

  // A page opened while another was going has not come in: it starts off
  // screen, before its first frame.
  useLayoutEffect(() => {
    if (topReady) return;
    cancelAnimation(pos);
    if (pos.get() > n - 1) pos.set(n - 1);
  }, [n, topKey, topReady, pos]);

  // The top page slides in once ready.
  useEffect(() => {
    if (!topReady || closing != null) return;
    // Wait two frames so the newly mounted list commits layout and native
    // views before the slide-in animation begins moving pixels.
    let inner = 0;
    const outer = requestAnimationFrame(() => {
      inner = requestAnimationFrame(() => {
        if (dragging.get()) return;
        pos.set(withTiming(n, { duration: OPEN_MS, easing: Easing.out(Easing.cubic) }));
      });
    });
    return () => {
      cancelAnimationFrame(outer);
      cancelAnimationFrame(inner);
    };
  }, [n, topReady, closing, pos, dragging]);

  // The closing page slides out, from where it is: one swiped most of the way goes quickly.
  const closingKey = closing?.key ?? null;
  useEffect(() => {
    if (closingKey == null) return;
    const finish = (key: string) => setClosing((current) => (current?.key === key ? null : current));
    // The pages between vanish: only the closing one is drawn over the one now on top.
    if (pos.get() > n + 1) pos.set(n + 1);
    let inner = 0;
    const outer = requestAnimationFrame(() => {
      inner = requestAnimationFrame(() => {
        const share = Math.min(1, Math.max(0, pos.get() - n));
        const duration = Math.max(MIN_CLOSE_MS, CLOSE_MS * share);
        pos.set(
          withTiming(n, { duration, easing: Easing.out(Easing.cubic) }, (finished) => {
            "worklet";
            if (finished) scheduleOnRN(finish, closingKey);
          }),
        );
      });
    });
    return () => {
      cancelAnimationFrame(outer);
      cancelAnimationFrame(inner);
    };
  }, [closingKey, n, pos]);

  // The layers that are frozen: those below the one under the top. While a
  // page closes, the one it uncovers is the top, and the one under that stays
  // live too: a second Back can follow at once.
  const frozenBelow = n - 1;
  const layers: ReactElement[] = [];
  const draw = (key: string, index: number, node: ReactNode) => {
    const leaving = closing != null && key === closing.key;
    layers.push(
      <StackLayer
        key={key}
        layerKey={key}
        index={index}
        pos={pos}
        dragging={dragging}
        width={width}
        covered={index < n || leaving}
        leaving={leaving}
        frozen={!leaving && index < frozenBelow}
        swipeBack={!leaving && index === n && index > 0 && topReady && !noSwipe.has(key)}
        onReady={markReady}
        onSwipeBack={setSwipeBack}
        onBack={onBack}
      >
        {node}
      </StackLayer>,
    );
  };
  draw(ROOT_KEY, 0, root);
  items.forEach((item, at) => draw(item.key, at + 1, item.node));
  if (closing != null) draw(closing.key, n + 1, closing.node);
  return <View style={styles.fill}>{layers}</View>;
}

/** `keys` with `key` added if it is not there, else removed. */
function toggled(keys: ReadonlySet<string>, key: string): ReadonlySet<string> {
  const next = new Set(keys);
  if (!next.delete(key)) next.add(key);
  return next;
}

function StackLayer({
  layerKey,
  index,
  pos,
  dragging,
  width,
  covered,
  leaving,
  frozen,
  swipeBack,
  onReady,
  onSwipeBack,
  onBack,
  children,
}: {
  layerKey: string;
  index: number;
  pos: SharedValue<number>;
  dragging: SharedValue<boolean>;
  width: number;
  covered: boolean;
  leaving: boolean;
  frozen: boolean;
  swipeBack: boolean;
  onReady: (key: string) => void;
  onSwipeBack: (key: string, enabled: boolean) => void;
  onBack: (key: string) => void;
  children: ReactNode;
}) {
  const colors = useColors();
  const layer = useMemo<Layer>(
    () => ({
      covered,
      markReady: () => onReady(layerKey),
      // `noSwipe` holds the keys that opted out: `enabled` removes it.
      setSwipeBack: (enabled) => onSwipeBack(layerKey, enabled),
    }),
    [covered, layerKey, onReady, onSwipeBack],
  );

  // The swipe started at the screen's left edge: it takes the page back.
  const fromEdge = useSharedValue(false);
  const dragStart = useSharedValue(0);
  const back = () => onBack(layerKey);
  const swipe = usePanGesture({
    enabled: swipeBack,
    // A vertical drag scrolls the page. A sideways one is the page's, so that
    // it is never a tap on what is under the finger; it goes back only from
    // the screen's left edge, as the system's does (a track's row takes the
    // swipes that start on it, see `SwipeRow`).
    activeOffsetX: [-16, 16],
    failOffsetY: [-12, 12],
    onBegin: (event) => {
      "worklet";
      fromEdge.set(event.absoluteX < BACK_EDGE);
    },
    onActivate: () => {
      "worklet";
      if (!fromEdge.get()) return;
      dragging.set(true);
      cancelAnimation(pos);
      dragStart.set(Math.min(index, Math.max(index - 1, pos.get())));
    },
    onUpdate: (event) => {
      "worklet";
      if (!fromEdge.get()) return;
      pos.set(Math.min(index, Math.max(index - 1, dragStart.get() - event.translationX / width)));
    },
    onDeactivate: (event) => {
      "worklet";
      if (!fromEdge.get()) return;
      dragging.set(false);
      const goBack =
        !event.canceled &&
        (event.translationX > width * BACK_RATIO || (event.translationX > 0 && event.velocityX > BACK_VELOCITY));
      if (goBack) {
        // The page closes from where the finger left it.
        scheduleOnRN(back);
      } else {
        pos.set(withSpring(index, { ...BACK_CANCEL_SPRING, velocity: -event.velocityX / width }));
      }
    },
  });

  const style = useAnimatedStyle(() => {
    // Positive: how far a page over this one is in; negative: how far this one is from being in.
    const over = pos.get() - index;
    const x = over < 0 ? Math.min(1, -over) * width : -Math.min(1, over) * width * UNDER_SHIFT;
    return { transform: [{ translateX: x }] };
  });
  const dimStyle = useAnimatedStyle(() => ({
    opacity: Math.min(1, Math.max(0, pos.get() - index)) * UNDER_DIM,
  }));

  return (
    <GestureDetector gesture={swipe}>
      <Animated.View
        accessibilityElementsHidden={covered}
        importantForAccessibility={covered ? "no-hide-descendants" : "auto"}
        // A page is over it, touches included: on Android too, where a touch
        // could go through its empty areas.
        style={[StyleSheet.absoluteFill, { backgroundColor: colors.background }, covered && styles.untouched, style]}
      >
        <LayerContext value={layer}>
          <Freeze freeze={frozen}>
            <Held held={leaving}>{children}</Held>
          </Freeze>
        </LayerContext>
        <Animated.View style={[StyleSheet.absoluteFill, styles.dim, styles.untouched, dimStyle]} />
      </Animated.View>
    </GestureDetector>
  );
}

/**
 * Its children as they last were while `held`: the parent's new props do not
 * reach them. Their own state and the app's snapshot still update them.
 */
const Held = React.memo(
  function Held({ children }: { held: boolean; children: ReactNode }) {
    return children;
  },
  (_, next) => next.held,
);

const styles = StyleSheet.create({
  fill: { flex: 1 },
  dim: { backgroundColor: "#000" },
  untouched: { pointerEvents: "none" },
});
