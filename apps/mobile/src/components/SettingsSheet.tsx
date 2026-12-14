import { createContext, useContext, type ReactNode } from "react";
import { View, type NativeScrollEvent, type NativeSyntheticEvent } from "react-native";
import { GestureDetector, usePanGesture } from "react-native-gesture-handler";
import { cancelAnimation, interpolate, useSharedValue, type SharedValue } from "react-native-reanimated";
import { scheduleOnRN } from "react-native-worklets";

/** Where the sheet is: 0 out of the screen, 1 at two thirds, 2 the whole screen. */
export const HIDDEN = 0;
export const HALF = 1;
export const FULL = 2;
/** The share of the screen the sheet leaves above it at first. */
export const HALF_TOP = 0.35;
/** How far a pull goes (px), or how fast (px/s), to change the sheet's place. */
const PULL = 80;
const PULL_VELOCITY = 800;

/** The sheet the settings pages are in (`app/settings/_layout.tsx`). */
export type SettingsSheet = {
  /** A page's scroll view takes these: scrolling grows the sheet, pulling past the top lowers it. */
  scroll: {
    onScroll: (event: NativeSyntheticEvent<NativeScrollEvent>) => void;
    onScrollEndDrag: (event: NativeSyntheticEvent<NativeScrollEvent>) => void;
    scrollEventThrottle: number;
  };
  /** Slides the sheet away, then leaves Settings. */
  close: () => void;
  /** What a pull of the sheet moves: its place, and the window's height it spans. */
  place: SharedValue<number>;
  height: number;
  /** Takes the sheet to a place: `HIDDEN` leaves Settings. */
  moveTo: (place: number) => void;
};

export const SettingsSheetContext = createContext<SettingsSheet | null>(null);

/** The sheet a settings page is in. */
export function useSettingsSheet(): SettingsSheet {
  const sheet = useContext(SettingsSheetContext);
  if (sheet == null) throw new Error("useSettingsSheet outside the settings sheet");
  return sheet;
}

/** Where the sheet's top is (px from the window's) at a place. */
export function sheetTop(place: number, height: number) {
  "worklet";
  return interpolate(place, [HIDDEN, HALF, FULL], [height, height * HALF_TOP, 0]);
}

/**
 * What pulls the sheet up and down: its grab handle and the header of each of
 * its pages. A tap goes through to the buttons in it; a drag moves the sheet,
 * which settles at two thirds or the whole screen, or goes, once let go.
 */
export function SheetPull({ children }: { children: ReactNode }) {
  const { place, height, moveTo } = useSettingsSheet();
  const start = useSharedValue(HALF);
  const pull = usePanGesture({
    activeOffsetY: [-8, 8],
    onActivate: () => {
      "worklet";
      // Taken from a spring on its way: from where it is, and from its size
      // the nearest (two thirds, or the whole screen) once let go.
      cancelAnimation(place);
      start.set(place.get());
    },
    onUpdate: (event) => {
      "worklet";
      const y = Math.min(height, Math.max(0, sheetTop(start.get(), height) + event.translationY));
      place.set(interpolate(y, [height, height * HALF_TOP, 0], [HIDDEN, HALF, FULL]));
    },
    onDeactivate: (event) => {
      "worklet";
      const from = start.get() > (HALF + FULL) / 2 ? FULL : HALF;
      // A drag the system took away (a call, an edge gesture) changes nothing.
      if (event.canceled) {
        scheduleOnRN(moveTo, from);
        return;
      }
      const down = event.translationY > PULL || event.velocityY > PULL_VELOCITY;
      const up = event.translationY < -PULL || event.velocityY < -PULL_VELOCITY;
      scheduleOnRN(moveTo, down ? (from === FULL ? HALF : HIDDEN) : up ? FULL : from);
    },
  });
  return (
    <GestureDetector gesture={pull}>
      <View collapsable={false}>{children}</View>
    </GestureDetector>
  );
}
