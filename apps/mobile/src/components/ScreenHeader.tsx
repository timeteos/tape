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
 * With `onTitlePress` the title is a menu button, marked by a small chevron.
 */
export default function ScreenHeader({
  title,
  trailing,
  onBack,
  backLabel,
  onTitlePress,
  titleLabel,
}: {
  title: string;
  trailing?: ReactNode;
  onBack?: () => void;
  /** Makes the title a button that opens a menu. */
  onTitlePress?: () => void;
  /** What the title button does, for a screen reader: "Choose what to show". */
  titleLabel?: string;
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
      {onTitlePress ? (
        <Pressable
          accessibilityRole="button"
          accessibilityLabel={title}
          accessibilityHint={titleLabel ?? "Opens a menu"}
          onPress={onTitlePress}
          style={({ pressed }) => [styles.titleButton, pressed && styles.pressed]}
        >
          <Text
            adjustsFontSizeToFit
            minimumFontScale={0.7}
            numberOfLines={1}
            style={[styles.title, styles.titleText]}
          >
            {title}
          </Text>
          <View style={styles.titleChevron}>
            <SharedIcon name="chevron" size={16} color={colors.secondary} />
          </View>
        </Pressable>
      ) : (
        <Text
          accessibilityRole="header"
          adjustsFontSizeToFit
          minimumFontScale={0.7}
          numberOfLines={1}
          style={styles.title}
        >
          {title}
        </Text>
      )}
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
  // The chevron follows the title; the button takes the room up to the accessories.
  titleButton: { alignItems: "center", flex: 1, flexDirection: "row", gap: 4, height: HEADER_HEIGHT },
  titleText: { flex: 0, flexShrink: 1 },
  titleChevron: { transform: [{ rotate: "90deg" }] },
  title: {
    color: colors.text,
    flex: 1,
    fontSize: 28,
    fontWeight: "700",
    letterSpacing: -0.4,
  },
});
