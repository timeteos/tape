import { useCallback, useEffect, useRef } from "react";
import {
  cancelAnimation,
  useSharedValue,
  withSpring,
  withTiming,
  type SharedValue,
} from "react-native-reanimated";
import { scheduleOnRN } from "react-native-worklets";
import { usePanGesture } from "react-native-gesture-handler";

/** A swipe goes to the next track (to the left) or the previous one (to the right). */
export type SwipeDirection = "next" | "previous";

/** Past this share of the page, or this speed (px/s), a horizontal swipe turns the page. */
const PAGE_RATIO = 0.25;
const PAGE_VELOCITY = 600;
/** Past this distance, or this speed (px/s), a downward swipe closes the player. */
const CLOSE_DISTANCE = 140;
const CLOSE_VELOCITY = 900;
/** How far the cover follows the finger where there is no track to go to. */
const RUBBER_BAND = 0.3;
const SLIDE_MS = 180;
/**
 * The spring that takes the covers or the page back where they were,
 * critically damped and clamped: it lands without passing its place and coming back.
 */
const SETTLE = { stiffness: 280, damping: 34, mass: 1, overshootClamping: true };
const AXIS_NONE = 0;
const AXIS_X = 1;
const AXIS_Y = 2;

/**
 * The pan of the player's top: horizontally it drags the covers (`scrollX`, in
 * px, cumulative around `restX = -pageIndex * pageWidth`), vertically it drags
 * the whole page down (`dragY`, the page's).
 * One axis wins per drag. A swipe that turns the page calls `onSwipe` once
 * the covers have slid in; a downward one calls `onClose` as the finger
 * lets go, from where the page is: closing takes it from there.
 */
export function usePlayerSwipes({
  pageWidth,
  pageIndex,
  dragY,
  hasPrevious,
  hasNext,
  enabled,
  onSwipe,
  onClose,
}: {
  pageWidth: number;
  pageIndex: number;
  dragY: SharedValue<number>;
  hasPrevious: boolean;
  hasNext: boolean;
  enabled: boolean;
  onSwipe: (direction: SwipeDirection) => void;
  onClose: () => void;
}): {
  gesture: ReturnType<typeof usePanGesture>;
  scrollX: SharedValue<number>;
  restX: SharedValue<number>;
  snapBack: () => void;
} {
  const scrollX = useSharedValue(0);
  const restX = useSharedValue(0);
  const beginX = useSharedValue(0);
  const beginY = useSharedValue(0);
  const startX = useSharedValue(0);
  const startY = useSharedValue(0);
  const axis = useSharedValue(AXIS_NONE);

  // Keep cumulative scroll aligned when the window width changes (rotation/resize).
  const prevWidth = useRef(pageWidth);
  useEffect(() => {
    if (prevWidth.current === pageWidth) return;
    prevWidth.current = pageWidth;
    const target = -pageIndex * pageWidth;
    restX.set(target);
    scrollX.set(target);
  }, [pageWidth, pageIndex, restX, scrollX]);

  const snapBack = useCallback(() => {
    scrollX.set(withSpring(restX.get(), SETTLE));
  }, [scrollX, restX]);

  const gesture = usePanGesture({
    enabled,
    activeOffsetX: [-12, 12],
    activeOffsetY: [-12, 12],
    onBegin: (event) => {
      "worklet";
      beginX.set(event.absoluteX);
      beginY.set(event.absoluteY);
    },
    // Only a drag takes the covers from a running animation: a tap neither
    // activates the pan nor ends it, and would leave them where it stopped them.
    onActivate: (event) => {
      "worklet";
      // Android PanGestureHandler resets translationX/Y to (0, 0) on activate;
      // use the travel since onBegin so horizontal swipes lock to AXIS_X immediately.
      const dx = Math.abs(event.absoluteX - beginX.get());
      const dy = Math.abs(event.absoluteY - beginY.get());
      axis.set(dx === 0 && dy === 0 ? AXIS_NONE : dx > dy ? AXIS_X : AXIS_Y);
      cancelAnimation(scrollX);
      cancelAnimation(dragY);
      startX.set(scrollX.get());
      startY.set(dragY.get());
    },
    onUpdate: (event) => {
      "worklet";
      if (axis.get() === AXIS_NONE) {
        const dx = Math.abs(event.translationX);
        const dy = Math.abs(event.translationY);
        if (dx === 0 && dy === 0) return;
        axis.set(dx > dy ? AXIS_X : AXIS_Y);
      }
      if (axis.get() === AXIS_X) {
        const base = restX.get();
        const raw = startX.get() - base + event.translationX;
        const blocked = raw > 0 ? !hasPrevious : !hasNext;
        scrollX.set(base + (blocked ? raw * RUBBER_BAND : raw));
      } else {
        dragY.set(Math.max(0, startY.get() + event.translationY));
      }
    },
    onDeactivate: (event) => {
      "worklet";
      const base = restX.get();
      // A drag the system took away (a call, an edge gesture) changes nothing.
      if (event.canceled) {
        scrollX.set(withSpring(base, { ...SETTLE, velocity: event.velocityX }));
        dragY.set(withSpring(0, { ...SETTLE, velocity: event.velocityY }));
        return;
      }
      if (axis.get() === AXIS_X) {
        const x = scrollX.get() - base;
        const vx = event.velocityX;
        const toNext =
          hasNext && (x < -pageWidth * PAGE_RATIO || (x < 0 && vx < -PAGE_VELOCITY));
        const toPrevious =
          hasPrevious && (x > pageWidth * PAGE_RATIO || (x > 0 && vx > PAGE_VELOCITY));
        if (toNext || toPrevious) {
          scrollX.set(
            withTiming(base + (toNext ? -pageWidth : pageWidth), { duration: SLIDE_MS }, (done) => {
              "worklet";
              if (done) scheduleOnRN(onSwipe, toNext ? "next" : "previous");
            }),
          );
        } else {
          scrollX.set(withSpring(base, { ...SETTLE, velocity: vx }));
        }
      } else if (axis.get() === AXIS_Y) {
        const y = dragY.get();
        if (y > CLOSE_DISTANCE || (y > 0 && event.velocityY > CLOSE_VELOCITY)) {
          scheduleOnRN(onClose);
        } else {
          dragY.set(withSpring(0, { ...SETTLE, velocity: event.velocityY }));
        }
      }
    },
  });

  return { gesture, scrollX, restX, snapBack };
}
