import { Platform, Pressable } from "react-native";

import { tapeMobileClient } from "@/src/tape/client";
import SharedIcon from "./SharedIcon";
import { makeStyles, useColors } from "./theme";

const { OutputPickerView } = tapeMobileClient;

/**
 * Where the sound goes: the system's own picker. On iOS, the system's button,
 * whose symbol follows the output in use (AirPlay, AirPods, a car…); on
 * Android, the output switcher of the media notification.
 */
export default function OutputButton() {
  const colors = useColors();
  const styles = useStyles();
  if (Platform.OS === "ios" && OutputPickerView) {
    // The native picker is the accessible element: VoiceOver reads it as AirPlay.
    return <OutputPickerView color={colors.secondary} activeColor={colors.accent} style={styles.button} />;
  }
  return (
    <Pressable
      accessibilityRole="button"
      accessibilityLabel="Audio output"
      onPress={() => tapeMobileClient.showOutputSwitcher()}
      style={({ pressed }) => [styles.button, pressed && styles.pressed]}
    >
      <SharedIcon name="speaker" size={18} color={colors.secondary} />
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
