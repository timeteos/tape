import type { ReactNode } from "react";
import { StyleSheet, View } from "react-native";

/**
 * The screen an album or artist page opens over. The page does not replace
 * the screen: this stays mounted, so its lists keep their scroll positions
 * for the way back; while the page is open it is neither seen nor read by
 * screen readers (the page covers it, touches included).
 */
export function UnderPage({
  covered,
  children,
}: {
  covered: boolean;
  children: ReactNode;
}) {
  return (
    <View
      accessibilityElementsHidden={covered}
      importantForAccessibility={covered ? "no-hide-descendants" : "auto"}
      style={[styles.under, covered && styles.covered]}
    >
      {children}
    </View>
  );
}

/** The page, over the whole of the screen. */
export function OverPage({ children }: { children: ReactNode }) {
  return <View style={StyleSheet.absoluteFill}>{children}</View>;
}

const styles = StyleSheet.create({
  under: { flex: 1 },
  // The page is over it, touches included: on Android too, where a touch
  // could go through its empty areas.
  covered: { pointerEvents: "none" },
});
