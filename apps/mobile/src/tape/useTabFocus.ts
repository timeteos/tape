import { useCallback, useEffect, useRef, useState } from "react";
import { useFocusEffect, useNavigation } from "expo-router";

/**
 * Where a tab stands: shown ("here"), hidden by a screen pushed over the tabs
 * ("covered": Now playing, Storage...), or left for
 * another tab ("away").
 */
export type TabFocus = "here" | "covered" | "away";

/**
 * Tracks whether a tab is shown, and runs `onAway` when the user leaves it for
 * another tab. A screen over the tabs only covers the tab: the album or artist
 * page it has open stays, so `onAway` is where the tab closes it.
 */
export function useTabFocus(onAway: () => void): TabFocus {
  const navigation = useNavigation();
  const [focus, setFocus] = useState<TabFocus>("away");
  const away = useRef(onAway);
  useEffect(() => {
    away.current = onAway;
  });
  useFocusEffect(
    useCallback(() => {
      setFocus("here");
      return () => {
        // The tabs navigator is the root stack's screen: it lost focus when a
        // screen of the stack covers it, not when another tab is chosen.
        const covered = navigation.getParent()?.isFocused() === false;
        setFocus(covered ? "covered" : "away");
        if (!covered) away.current();
      };
    }, [navigation]),
  );
  return focus;
}
