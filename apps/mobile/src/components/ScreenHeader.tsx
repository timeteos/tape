import type { ReactNode } from "react";
import { Pressable, StyleSheet, Text, View } from "react-native";
import SharedIcon from "./SharedIcon";
import { colors } from "./theme";

/** The height of the header of every screen, tabs and pages alike. */
export const HEADER_HEIGHT = 56;
/** The screens' side margin. */
export const GUTTER = 16;

/**
 * The title of a screen, at the same place and size on every screen: the
 * title on the left, after a back button on a page over a tab, and optional
 * accessories (buttons) on the right. A long title shrinks to fit its line.
 */
export default function ScreenHeader({
  title,
  trailing,
  onBack,
  backLabel,
}: {
  title: string;
  trailing?: ReactNode;
  onBack?: () => void;
  /** Where the back button goes: "Library", "Search". */
  backLabel?: string;
}) {
  return (
    <View style={styles.header}>
      {onBack ? (
        <Pressable
          accessibilityRole="button"
          accessibilityLabel={backLabel ? `Back to ${backLabel}` : "Back"}
          hitSlop={8}
          onPress={onBack}
          style={({ pressed }) => [styles.back, pressed && styles.pressed]}
        >
          <View style={styles.backIcon}>
            <SharedIcon name="chevron" size={20} color={colors.text} />
          </View>
        </Pressable>
      ) : null}
      <Text
        accessibilityRole="header"
        adjustsFontSizeToFit
        minimumFontScale={0.7}
        numberOfLines={1}
        style={styles.title}
      >
        {title}
      </Text>
      {trailing ? <View style={styles.trailing}>{trailing}</View> : null}
    </View>
  );
}

const styles = StyleSheet.create({
  header: {
    alignItems: "center",
    flexDirection: "row",
    gap: 8,
    height: HEADER_HEIGHT,
    // A button on the right is 44 wide around its icon.
    paddingLeft: GUTTER,
    paddingRight: GUTTER - 10,
  },
  // The chevron sits in the gutter's place, its tap area reaching the edge.
  back: { alignItems: "center", height: 44, justifyContent: "center", marginLeft: -12, width: 36 },
  backIcon: { transform: [{ rotate: "180deg" }] },
  trailing: { alignItems: "center", flexDirection: "row", gap: 4 },
  pressed: { opacity: 0.6 },
  title: {
    color: colors.text,
    flex: 1,
    fontSize: 28,
    fontWeight: "700",
    letterSpacing: -0.4,
  },
});
