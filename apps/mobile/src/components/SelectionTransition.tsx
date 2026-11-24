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
const FADE_OUT_MS = 120;
/** How long the new content takes to fade in, and rises: it settles at its place. */
const FADE_IN_MS = 220;
const RISE = 8;
/** The longest the old content stays hidden for a request that changes nothing. */
const WAIT_MS = 1500;

export type SelectionTransitionHandle = {
  /** A change of the selection was asked for: the old content fades out now. */
  begin: () => void;
  /** The change was refused: the content stays as it was. */
  abort: () => void;
};

/** The new content shows from a little below its place, rising to it as it fades in. */
function fadeIn(opacity: SharedValue<number>, lift: SharedValue<number>, rise: number, ms: number) {
  const timing = { duration: ms, easing: Easing.out(Easing.cubic) };
  lift.set(rise);
  opacity.set(0);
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
 * is the one that goes; a change that comes from elsewhere (the core, which
 * deletes a selected tag) has no old content to fade, and the new one only
 * fades in. Reduced motion: a short fade, with no rise.
 *
 * `children` is given whether the selection is changing, and what it draws is
 * what is held.
 */
export default function SelectionTransition({
  selection,
  ready,
  style,
  ref,
  children,
}: {
  /** What the content is of: it changes with the selection. */
  selection: string;
  /** Whether the content of `selection` can show: measured, with its first rows. */
  ready: boolean;
  style: StyleProp<ViewStyle>;
  ref?: Ref<SelectionTransitionHandle>;
  children: (changing: boolean) => ReactNode;
}) {
  const reduced = useReducedMotion();
  const rise = reduced ? 0 : RISE;
  const inMs = reduced ? FADE_OUT_MS : FADE_IN_MS;
  const opacity = useSharedValue(0);
  const lift = useSharedValue(0);
  // The selection whose content was last shown: none yet, so the first content fades in too.
  const [revealed, setRevealed] = useState<string | null>(null);
  // Between the request and the new content: the old content as it was, while it fades out, then waiting.
  const [transition, setTransition] = useState<
    { kind: "leaving"; content: ReactNode } | { kind: "waiting" } | null
  >(null);
  const changing = revealed !== selection;
  const content = children(changing);
  const latest = useRef<ReactNode>(null);
  useEffect(() => {
    latest.current = content;
  });
  useImperativeHandle(ref, () => ({
    begin: () => {
      const held = latest.current;
      setTransition((was) => (was?.kind === "leaving" ? was : { kind: "leaving", content: held }));
      opacity.set(withTiming(0, { duration: FADE_OUT_MS, easing: Easing.out(Easing.quad) }));
    },
    abort: () => {
      setTransition(null);
      opacity.set(withTiming(1, { duration: FADE_OUT_MS }));
    },
  }));
  const leaving = transition?.kind === "leaving";
  useEffect(() => {
    if (!leaving) return;
    const timer = setTimeout(() => setTransition({ kind: "waiting" }), FADE_OUT_MS);
    return () => clearTimeout(timer);
  }, [leaving]);
  // The old content was faded out for a change that has not come, nor is coming.
  const waiting = transition?.kind === "waiting";
  useEffect(() => {
    if (!waiting || changing) return;
    const timer = setTimeout(() => {
      setTransition(null);
      opacity.set(withTiming(1, { duration: inMs }));
    }, WAIT_MS);
    return () => clearTimeout(timer);
  }, [waiting, changing, opacity, inMs]);
  useEffect(() => {
    if (!changing || leaving) return;
    if (!ready) {
      // Nothing to show yet: not the old content, which a change that is not
      // asked for here (the core's) did not fade out.
      opacity.set(0);
      return;
    }
    // The content is shown at nothing, and then fades in: from the frames after
    // its first, which a long list that is laid out would make a jump of.
    opacity.set(0);
    lift.set(rise);
    // eslint-disable-next-line react-hooks/set-state-in-effect
    setRevealed(selection);
    setTransition(null);
  }, [changing, leaving, ready, selection, opacity, lift, rise]);
  useEffect(() => {
    if (revealed == null) return;
    let second = 0;
    const first = requestAnimationFrame(() => {
      second = requestAnimationFrame(() => fadeIn(opacity, lift, rise, inMs));
    });
    return () => {
      cancelAnimationFrame(first);
      cancelAnimationFrame(second);
    };
  }, [revealed, opacity, lift, rise, inMs]);
  const animated = useAnimatedStyle(() => ({
    opacity: opacity.get(),
    transform: [{ translateY: lift.get() }],
  }));
  // The new content is hidden from the frame it is rendered, which an animated
  // style, set from the UI thread a frame later, would not do.
  const hidden = changing && !leaving;
  return (
    <View style={[style, hidden && styles.hidden]}>
      <Animated.View style={[styles.fill, animated]}>
        {transition?.kind === "leaving" ? transition.content : content}
      </Animated.View>
    </View>
  );
}

const styles = StyleSheet.create({
  fill: { flex: 1 },
  hidden: { opacity: 0 },
});
