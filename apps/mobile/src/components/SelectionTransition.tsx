import { useEffect, useImperativeHandle, useRef, useState, type ReactNode, type Ref } from "react";
import { StyleSheet, View, type StyleProp, type ViewStyle } from "react-native";
import Animated, {
  Easing,
  useAnimatedStyle,
  useReducedMotion,
  useSharedValue,
  withTiming,
  type SharedValue,
} from "react-native-reanimated";

/** How long the old content takes to fade out. */
export const FADE_OUT_MS = 120;
/** How long the new content takes to fade in, and rises: it settles at its place. */
export const FADE_IN_MS = 220;
const RISE = 8;
/** The longest the old content stays hidden for a request that changes nothing. */
const WAIT_MS = 1500;
/** How long the new content may take to be there before `stuck` shows in its place. */
const STUCK_MS = 3000;

export type SelectionTransitionHandle = {
  /** A change of the selection was asked for: the old content fades out now. */
  begin: () => void;
  /** The change was refused: the content stays as it was. */
  abort: () => void;
};

/** Shows the content, from the opacity it has now and the rise it was put at. */
function fadeIn(opacity: SharedValue<number>, lift: SharedValue<number>, ms: number) {
  const timing = { duration: ms, easing: Easing.out(Easing.cubic) };
  opacity.set(withTiming(1, timing));
  lift.set(withTiming(0, timing));
}

/**
 * The content of the Library under its header, through a change of the tag
 * selection: the old content fades out, then the new one fades in once it is
 * `ready` (its heading measured, its first rows there) and never before,
 * since it would be laid out for the old heading. Only a change of `selection`
 * shows it: not a sort, a filter or a tab. Whoever asks for the change calls
 * `begin` first, so that the old content (as it was drawn, held while it fades)
 * is the one that goes; a change that comes from elsewhere (Home, a sync, the
 * core deleting a selected tag) has no old content to fade, and the new one
 * only fades in. Whatever happens, the content ends visible: whenever it is
 * of the selection it was last shown for, and nothing is asked for, it fades
 * back in. A new content that is not `ready` after a while (its listing did
 * not load) is not a blank: `stuck` shows in its place, with what to do. Reduced
 * motion: a short fade, with no rise.
 *
 * `children` is given whether the selection is changing, and what it draws is
 * what is held.
 */
export default function SelectionTransition({
  selection,
  ready,
  stuck,
  style,
  ref,
  children,
}: {
  /** What the content is of: it changes with the selection. */
  selection: string;
  /** Whether the content of `selection` can show: measured, with its first rows. */
  ready: boolean;
  /** What shows when the content of `selection` does not come: the error, and a way out. */
  stuck: ReactNode;
  style: StyleProp<ViewStyle>;
  ref?: Ref<SelectionTransitionHandle>;
  children: (changing: boolean) => ReactNode;
}) {
  const reduced = useReducedMotion();
  const opacity = useSharedValue(0);
  const lift = useSharedValue(0);
  // What the motion is now. Switching reduced motion on or off is no reason to
  // fade: the next fade is the one that reads it.
  const motion = useRef({ rise: RISE, inMs: FADE_IN_MS });
  useEffect(() => {
    motion.current = reduced
      ? { rise: 0, inMs: FADE_OUT_MS }
      : { rise: RISE, inMs: FADE_IN_MS };
  }, [reduced]);
  // The selection whose content was last shown: none yet, so the first content fades in too.
  const [revealed, setRevealed] = useState<string | null>(null);
  // Between the request and the new content: the old content as it was, while it fades out, then waiting.
  const [transition, setTransition] = useState<
    { kind: "leaving"; content: ReactNode } | { kind: "waiting" } | null
  >(null);
  // A fade that is scheduled is dropped when another change is asked for.
  const generation = useRef(0);
  // Whether the selection changed since the request: when it is back to what
  // is shown, the content comes back at once.
  const changed = useRef(false);
  const changing = revealed !== selection;
  const leaving = transition?.kind === "leaving";
  // Nothing is asked for, nor changing: the content shows (or fades in).
  const settled = !changing && transition === null;
  const content = children(changing);
  // What is held for a fade-out is what showed.
  const latest = useRef<ReactNode>(null);
  useEffect(() => {
    if (settled) latest.current = content;
  });
  useImperativeHandle(ref, () => ({
    begin: () => {
      generation.current += 1;
      // Already out, or on its way out: the request waits for its content.
      if (transition !== null) return;
      if (changing) {
        changed.current = true;
        setTransition({ kind: "waiting" });
        return;
      }
      changed.current = false;
      const held = latest.current;
      setTransition((was) => was ?? { kind: "leaving", content: held });
      opacity.set(withTiming(0, { duration: FADE_OUT_MS, easing: Easing.out(Easing.quad) }));
    },
    abort: () => {
      generation.current += 1;
      changed.current = false;
      setTransition(null);
    },
  }));
  useEffect(() => {
    if (!leaving) return;
    const timer = setTimeout(() => setTransition({ kind: "waiting" }), FADE_OUT_MS);
    return () => clearTimeout(timer);
  }, [leaving]);
  useEffect(() => {
    if (transition === null) return;
    if (changing) {
      changed.current = true;
      return;
    }
    if (transition.kind !== "waiting") return;
    if (changed.current) {
      // The selection went and came back: what shows is as it was.
      setTransition(null);
      return;
    }
    // The request has not changed anything, nor may it: show the content again.
    const timer = setTimeout(() => setTransition(null), WAIT_MS);
    return () => clearTimeout(timer);
  }, [transition, changing]);
  useEffect(() => {
    if (!changing || leaving) return;
    if (!ready) {
      // Nothing to show yet: not the old content, which a change that is not
      // asked for here (Home's, the core's) did not fade out.
      opacity.set(0);
      return;
    }
    // The new content is put at nothing, a little low, and fades in once it is
    // in place (below), from the frames after its first, which a long list
    // that is laid out would make a jump of.
    opacity.set(0);
    lift.set(motion.current.rise);
    // eslint-disable-next-line react-hooks/set-state-in-effect
    setRevealed(selection);
    setTransition(null);
  }, [changing, leaving, ready, selection, opacity, lift]);
  useEffect(() => {
    if (!settled) return;
    const mine = generation.current;
    let second = 0;
    const first = requestAnimationFrame(() => {
      second = requestAnimationFrame(() => {
        if (generation.current === mine) fadeIn(opacity, lift, motion.current.inMs);
      });
    });
    return () => {
      cancelAnimationFrame(first);
      cancelAnimationFrame(second);
    };
  }, [settled, opacity, lift]);
  // The selection whose content did not come in time.
  const [lateFor, setLateFor] = useState<string | null>(null);
  const waitingForContent = changing && !leaving && !ready;
  useEffect(() => {
    if (!waitingForContent) return;
    const timer = setTimeout(() => setLateFor(selection), STUCK_MS);
    return () => {
      clearTimeout(timer);
      setLateFor(null);
    };
  }, [waitingForContent, selection]);
  const late = waitingForContent && lateFor === selection;
  const animated = useAnimatedStyle(() => ({
    opacity: opacity.get(),
    transform: [{ translateY: lift.get() }],
  }));
  // The new content is hidden from the frame it is rendered, which an animated
  // style, set from the UI thread a frame later, would not do.
  const hidden = changing && !leaving;
  return (
    <View style={style}>
      {/* Content that is out, or going out, takes no touch: a tab tapped on it would be a choice nobody saw. */}
      <View
        pointerEvents={hidden || transition ? "none" : "auto"}
        style={[styles.fill, hidden && styles.hidden]}
      >
        <Animated.View style={[styles.fill, animated]}>
          {transition?.kind === "leaving" ? transition.content : content}
        </Animated.View>
      </View>
      {late ? <View style={StyleSheet.absoluteFill}>{stuck}</View> : null}
    </View>
  );
}

const styles = StyleSheet.create({
  fill: { flex: 1 },
  hidden: { opacity: 0 },
});
