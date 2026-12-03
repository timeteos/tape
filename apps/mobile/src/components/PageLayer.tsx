import React, { createContext, useContext, useEffect, useState, type ReactNode } from "react";
import { StyleSheet, useWindowDimensions, View } from "react-native";
import { GestureDetector, usePanGesture } from "react-native-gesture-handler";
import Animated, { cancelAnimation, Easing, useAnimatedStyle, useSharedValue, withSpring, withTiming } from "react-native-reanimated";
import { scheduleOnRN } from "react-native-worklets";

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

type Layer = {
  /** The page has what it shows: it may slide in. */
  markReady: () => void;
  /** A page opened over this page: the swipe is the deeper one's. */
  setCovered: (covered: boolean) => void;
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

/** [`usePageReady`] for a page that is not a component of its own. */
export function PageReady({ ready }: { ready: boolean }) {
  usePageReady(ready);
  return null;
}

/**
 * A screen and the page that opens over it (an album, an artist, a Library
 * listing). The page comes in from the right while the screen moves a little
 * to the left and darkens; closing does the opposite. A swipe to the right
 * on the page takes it back with the finger: past a third of the width, or
 * quick enough, it calls `onBack`.
 *
 * The screen under the page stays mounted, so its lists keep their scroll
 * positions for the way back. While a page is over it, it is neither touched
 * nor read by screen readers, and it is not rendered again: what changes
 * under a page shows once the page is gone.
 *
 * `children` is the page, `null` when there is none. A page that closes is
 * still shown as it last was while it slides out: what its props would
 * become once closed (the catalog's next view, an empty target) never shows.
 */
export function PageLayers({
  under,
  onBack,
  swipeBack = true,
  children,
}: {
  under: ReactNode;
  onBack: () => void;
  /** `false`: the page does not go back with a swipe (a tag being edited). */
  swipeBack?: boolean;
  children: ReactNode | null;
}) {
  const open = children != null;
  const { width } = useWindowDimensions();
  // Whether the page is on screen: from the moment it opens until it is out.
  const [present, setPresent] = useState(open);
  if (open && !present) setPresent(true);
  // The page has its content, or has waited long enough: it slides in.
  const [ready, setReady] = useState(false);
  if (!open && ready) setReady(false);
  // Each opening is a page of its own: one opened again while it closes is
  // not the closing one.
  const [opened, setOpened] = useState({ open, count: 0 });
  if (opened.open !== open) setOpened({ open, count: open ? opened.count + 1 : opened.count });
  const [covered, setCovered] = useState(false);

  // A page over this one's page, in a layer inside it.
  const parent = useContext(LayerContext);
  useEffect(() => {
    if (parent == null) return;
    parent.setCovered(present);
    return () => parent.setCovered(false);
  }, [parent, present]);
  const [layer] = useState<Layer>(() => ({ markReady: () => setReady(true), setCovered }));

  useEffect(() => {
    if (!open || ready) return;
    const timer = setTimeout(() => setReady(true), READY_WAIT_MS);
    return () => clearTimeout(timer);
  }, [open, ready]);

  const progress = useSharedValue(0);
  // Where the page was when the finger took it, and whether a drag is active.
  const dragStart = useSharedValue(1);
  const dragging = useSharedValue(false);
  useEffect(() => {
    if (open && ready) {
      // Wait two frames so the newly mounted list commits layout and native
      // views before the slide-in animation begins moving pixels.
      let inner = 0;
      const outer = requestAnimationFrame(() => {
        inner = requestAnimationFrame(() => {
          if (!dragging.get()) {
            progress.set(withTiming(1, { duration: OPEN_MS, easing: Easing.out(Easing.cubic) }));
          }
        });
      });
      return () => {
        cancelAnimationFrame(outer);
        cancelAnimationFrame(inner);
      };
    }
    if (open) {
      // Opened again while it closed: it waits where it is for its content.
      cancelAnimation(progress);
    } else if (present) {
      // From where it is: a page swiped most of the way goes quickly.
      const duration = Math.max(MIN_CLOSE_MS, CLOSE_MS * Math.min(1, Math.max(0, progress.get())));
      progress.set(
        withTiming(0, { duration, easing: Easing.out(Easing.cubic) }, (finished) => {
          "worklet";
          if (finished) scheduleOnRN(setPresent, false);
        }),
      );
    }
  }, [open, ready, present, progress, dragging]);

  // The swipe started at the screen's left edge: it takes the page back.
  const fromEdge = useSharedValue(false);
  const swipe = usePanGesture({
    enabled: open && ready && !covered && swipeBack,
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
      cancelAnimation(progress);
      dragStart.set(Math.min(1, Math.max(0, progress.get())));
    },
    onUpdate: (event) => {
      "worklet";
      if (!fromEdge.get()) return;
      progress.set(Math.min(1, Math.max(0, dragStart.get() - event.translationX / width)));
    },
    onDeactivate: (event) => {
      "worklet";
      if (!fromEdge.get()) return;
      dragging.set(false);
      const back =
        !event.canceled &&
        (event.translationX > width * BACK_RATIO || (event.translationX > 0 && event.velocityX > BACK_VELOCITY));
      if (back) {
        // The page closes from where the finger left it.
        scheduleOnRN(onBack);
      } else {
        progress.set(
          withSpring(1, { ...BACK_CANCEL_SPRING, velocity: -event.velocityX / width }),
        );
      }
    },
  });

  const underStyle = useAnimatedStyle(() => {
    const p = Math.min(1, Math.max(0, progress.get()));
    return { transform: [{ translateX: -p * width * UNDER_SHIFT }] };
  });
  const dimStyle = useAnimatedStyle(() => ({
    opacity: Math.min(1, Math.max(0, progress.get())) * UNDER_DIM,
  }));
  const overStyle = useAnimatedStyle(() => {
    const p = Math.min(1, Math.max(0, progress.get()));
    return { transform: [{ translateX: (1 - p) * width }] };
  });

  return (
    <View style={styles.fill}>
      <Animated.View
        accessibilityElementsHidden={present}
        importantForAccessibility={present ? "no-hide-descendants" : "auto"}
        // The page is over it, touches included: on Android too, where a
        // touch could go through its empty areas.
        style={[styles.fill, present && styles.untouched, underStyle]}
      >
        <Covered covered={present}>{under}</Covered>
      </Animated.View>
      {present ? (
        <>
          <Animated.View style={[StyleSheet.absoluteFill, styles.dim, styles.untouched, dimStyle]} />
          <GestureDetector gesture={swipe}>
            <Animated.View style={[StyleSheet.absoluteFill, !open && styles.untouched, overStyle]}>
              <LayerContext value={layer}>
                <Frozen key={opened.count} frozen={!open}>{children}</Frozen>
              </LayerContext>
            </Animated.View>
          </GestureDetector>
        </>
      ) : null}
    </View>
  );
}

/**
 * Its children as they last were while `frozen`: the parent's new props do
 * not reach them. Their own state and the app's snapshot still update them.
 */
const Frozen = React.memo(
  function Frozen({ children }: { frozen: boolean; children: ReactNode }) {
    return children;
  },
  (_, next) => next.frozen,
);

/**
 * The screen under a page, not rendered again while `covered`, from the
 * render that covers it on: it still takes the props of that render (a list
 * told that it is covered stops asking for rows).
 */
const Covered = React.memo(
  function Covered({ children }: { covered: boolean; children: ReactNode }) {
    return children;
  },
  (previous, next) => previous.covered && next.covered,
);

const styles = StyleSheet.create({
  fill: { flex: 1 },
  dim: { backgroundColor: "#000" },
  untouched: { pointerEvents: "none" },
});
