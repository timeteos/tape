import type { ReactNode } from "react";
import { Pressable, View } from "react-native";
import { Text } from "./Text";
import SharedIcon from "./SharedIcon";
import { makeStyles } from "./theme";

/** The height of the header of every screen, tabs and pages alike. */
export const HEADER_HEIGHT = 56;
/** The screens' side margin. */
export const GUTTER = 16;

/**
 * The top bar with an optional back button and title on the left and
 * accessories on the right. A long title shrinks to fit its line.
 */
export default function ScreenHeader({
  title,
  trailing,
  onBack,
  backLabel,
}: {
  title?: string;
  trailing?: ReactNode;
  onBack?: () => void;
  /** Where the back button goes: "Library", "Search". */
  backLabel?: string;
}) {
  const styles = useStyles();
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
            <SharedIcon name="chevron" size={20} />
          </View>
        </Pressable>
      ) : null}
      {title === undefined ? (
        <View style={styles.spacer} />
      ) : (
        <Text accessibilityRole="header" style={styles.title}
          adjustsFontSizeToFit minimumFontScale={0.7} numberOfLines={1}>
          {title}
        </Text>
      )}
      {trailing ? <View style={styles.trailing}>{trailing}</View> : null}
    </View>
  );
}

const useStyles = makeStyles((colors) => ({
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
  spacer: { flex: 1 },
  title: {
    color: colors.text,
    flex: 1,
    fontSize: 28,
    fontWeight: "700",
    letterSpacing: -0.4,
  },
}));
