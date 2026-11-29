import { Pressable } from "react-native";

import SharedIcon from "./SharedIcon";
import { makeStyles } from "./theme";

/**
 * The height of the row at the top of Now playing and of the Tracklist: the
 * same on both, for their down buttons to be at the same place.
 */
export const PLAYER_TOP_HEIGHT = 48;

/** The down button, in the middle of that row: the player closes into the bar above the tab bar. */
export default function PlayerClose({ onPress }: { onPress: () => void }) {
  const styles = useStyles();
  return (
    <Pressable
      accessibilityRole="button"
      accessibilityLabel="Close the player"
      onPress={onPress}
      style={({ pressed }) => [styles.button, pressed && styles.pressed]}
    >
      <SharedIcon name="chevronDown" size={26} />
    </Pressable>
  );
}

const useStyles = makeStyles(() => ({
  button: {
    width: 44,
    height: 44,
    alignItems: "center",
    justifyContent: "center",
  },
  pressed: { opacity: 0.6 },
}));
