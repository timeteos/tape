import { useCallback, useEffect, useRef, useState } from "react";
import { useFocusEffect, useNavigation } from "expo-router";

/**
 * Where a tab stands: shown ("here"), hidden by a screen pushed over the tabs
 * ("covered": Now playing, Settings...), or left for another tab ("away").
 */
export type TabFocus = "here" | "covered" | "away";

/**
 * Tracks whether a tab is shown. A tab left keeps where it was (an album's
 * page, a Library listing): its button brings it back there.
 */
export function useTabFocus(): TabFocus {
  const navigation = useNavigation();
  const [focus, setFocus] = useState<TabFocus>("away");
  useFocusEffect(
    useCallback(() => {
      setFocus("here");
      return () => {
        // The tabs navigator is the root stack's screen: it lost focus when a
        // screen of the stack covers it, not when another tab is chosen.
        const covered = navigation.getParent()?.isFocused() === false;
        setFocus(covered ? "covered" : "away");
      };
    }, [navigation]),
  );
  return focus;
}

/**
 * Runs `onRoot` when the tab's button is pressed while the tab is shown: it
 * comes back to its root (its open pages close), or, already there, to the
 * root's top. From another tab, the button only brings the tab back where it
 * was.
 */
export function useTabRoot(onRoot: () => void) {
  const navigation = useNavigation();
  const root = useRef(onRoot);
  useEffect(() => {
    root.current = onRoot;
  });
  useEffect(
    () =>
      navigation.addListener("tabPress" as never, () => {
        // Pressed before the tabs change: focused only if it was already shown.
        if (navigation.isFocused()) root.current();
      }),
    [navigation],
  );
}
