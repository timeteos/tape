import { createContext, useContext } from "react";
import type { NativeScrollEvent, NativeSyntheticEvent } from "react-native";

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
};

export const SettingsSheetContext = createContext<SettingsSheet | null>(null);

/** The sheet a settings page is in. */
export function useSettingsSheet(): SettingsSheet {
  const sheet = useContext(SettingsSheetContext);
  if (sheet == null) throw new Error("useSettingsSheet outside the settings sheet");
  return sheet;
}
