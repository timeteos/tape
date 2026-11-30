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
 * The spring that takes the covers or the page back where they were:
 * critically damped (damping = 2√stiffness), so it lands without passing
 * its place and coming back.
 */
const SETTLE = { stiffness: 220, damping: 30, overshootClamping: true };
const AXIS_NONE = 0;
const AXIS_X = 1;
const AXIS_Y = 2;

/**
 * The pan of the player's top: horizontally it drags the covers (`dragX`, in
 * px, 0 when settled), vertically it drags the whole page down (`dragY`, the
 * page's).
 * One axis wins per drag. A swipe that turns the page calls `onSwipe` once
 * the covers have slid in; a downward one calls `onClose` as the finger
 * lets go, from where the page is: closing takes it from there.
 */
export function usePlayerSwipes({
  pageWidth,
  dragY,
  hasPrevious,
  hasNext,
  enabled,
  onSwipe,
  onClose,
}: {
  pageWidth: number;
  dragY: SharedValue<number>;
  hasPrevious: boolean;
  hasNext: boolean;
  enabled: boolean;
  onSwipe: (direction: SwipeDirection) => void;
  onClose: () => void;
}): { gesture: ReturnType<typeof usePanGesture>; dragX: SharedValue<number> } {
  const dragX = useSharedValue(0);
  const axis = useSharedValue(AXIS_NONE);

  const gesture = usePanGesture({
    enabled,
    activeOffsetX: [-12, 12],
    activeOffsetY: [-12, 12],
    // Only a drag takes the covers from a running animation: a tap neither
    // activates the pan nor ends it, and would leave them where it stopped them.
    onActivate: () => {
      "worklet";
      axis.set(AXIS_NONE);
      cancelAnimation(dragX);
      cancelAnimation(dragY);
    },
    onUpdate: (event) => {
      "worklet";
      if (axis.get() === AXIS_NONE) {
        axis.set(
          Math.abs(event.translationX) > Math.abs(event.translationY) ? AXIS_X : AXIS_Y,
        );
      }
      if (axis.get() === AXIS_X) {
        const x = event.translationX;
        const blocked = x > 0 ? !hasPrevious : !hasNext;
        dragX.set(blocked ? x * RUBBER_BAND : x);
      } else {
        dragY.set(Math.max(0, event.translationY));
      }
    },
    onDeactivate: (event) => {
      "worklet";
      // A drag the system took away (a call, an edge gesture) changes nothing.
      if (event.canceled) {
        dragX.set(withSpring(0, SETTLE));
        dragY.set(withSpring(0, SETTLE));
        return;
      }
      if (axis.get() === AXIS_X) {
        const x = event.translationX;
        const vx = event.velocityX;
        const toNext =
          hasNext && (x < -pageWidth * PAGE_RATIO || (x < 0 && vx < -PAGE_VELOCITY));
        const toPrevious =
          hasPrevious && (x > pageWidth * PAGE_RATIO || (x > 0 && vx > PAGE_VELOCITY));
        if (toNext || toPrevious) {
          dragX.set(
            withTiming(toNext ? -pageWidth : pageWidth, { duration: SLIDE_MS }, (done) => {
              "worklet";
              if (done) scheduleOnRN(onSwipe, toNext ? "next" : "previous");
            }),
          );
        } else {
          dragX.set(withSpring(0, SETTLE));
        }
      } else if (axis.get() === AXIS_Y) {
        if (
          event.translationY > CLOSE_DISTANCE ||
          (event.translationY > 0 && event.velocityY > CLOSE_VELOCITY)
        ) {
          scheduleOnRN(onClose);
        } else {
          dragY.set(withSpring(0, SETTLE));
        }
      }
    },
  });

  return { gesture, dragX };
}
