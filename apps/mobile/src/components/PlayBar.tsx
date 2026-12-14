import { Pressable, View } from "react-native";
import { Text } from "./Text";
import SharedIcon, { type SharedIconName } from "./SharedIcon";
import { GUTTER } from "./ScreenHeader";
import { makeStyles, useColors } from "./theme";

/** The height of the bar: the same on every view that lists tracks. */
const PLAY_BAR_HEIGHT = 68;

/**
 * Play and Shuffle, side by side across the screen. Every view that lists
 * tracks puts it directly under its heading and above the list, so the
 * buttons are at the same place and size on all of them.
 */
export default function PlayBar({
  disabled,
  onPlay,
  onShuffle,
}: {
  /** Nothing of the view is on this phone. */
  disabled: boolean;
  onPlay: () => void;
  onShuffle: () => void;
}) {
  const styles = useStyles();
  return (
    <View pointerEvents="box-none" style={styles.bar}>
      <PlayBarButton icon="play" label="Play" primary disabled={disabled} onPress={onPlay} />
      <PlayBarButton icon="shuffle" label="Shuffle" disabled={disabled} onPress={onShuffle} />
    </View>
  );
}

function PlayBarButton({
  icon,
  label,
  primary = false,
  disabled,
  onPress,
}: {
  icon: SharedIconName;
  label: string;
  primary?: boolean;
  disabled: boolean;
  onPress: () => void;
}) {
  const colors = useColors();
  const styles = useStyles();
  const tint = primary ? colors.onAccent : colors.text;
  return (
    <Pressable
      accessibilityRole="button"
      accessibilityLabel={label}
      accessibilityState={{ disabled }}
      disabled={disabled}
      onPress={onPress}
      style={({ pressed }) => [
        styles.button,
        primary && styles.primary,
        disabled && styles.disabled,
        pressed && styles.pressed,
      ]}
    >
      <SharedIcon name={icon} size={16} color={tint} />
      <Text style={[styles.label, { color: tint }]}>{label}</Text>
    </Pressable>
  );
}

const useStyles = makeStyles((colors) => ({
  bar: {
    alignItems: "center",
    flexDirection: "row",
    gap: 8,
    height: PLAY_BAR_HEIGHT,
    paddingHorizontal: GUTTER,
  },
  button: {
    alignItems: "center",
    backgroundColor: colors.raised,
    borderRadius: 22,
    flex: 1,
    flexDirection: "row",
    gap: 8,
    height: 44,
    justifyContent: "center",
  },
  primary: { backgroundColor: colors.accent },
  label: { fontSize: 15, fontWeight: "600" },
  disabled: { opacity: 0.35 },
  pressed: { opacity: 0.65 },
}));
