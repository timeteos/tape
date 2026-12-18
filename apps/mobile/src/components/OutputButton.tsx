import { Platform, Pressable, StyleSheet, View } from "react-native";

import { tapeMobileClient } from "@/src/tape/client";
import SharedIcon from "./SharedIcon";
import { Text } from "./Text";
import { makeStyles, useColors } from "./theme";

const { OutputPickerView } = tapeMobileClient;

/** The system routes this phone's audio independently of Tape's selected player. */
export default function OutputButton({ row = false, onOpen }: { row?: boolean; onOpen?: () => void }) {
  const colors = useColors();
  const styles = useStyles();
  const label = row && (
    <>
      <Text style={styles.label}>Audio output</Text>
      <SharedIcon name="chevron" size={16} color={colors.muted} />
    </>
  );
  if (Platform.OS === "ios" && OutputPickerView) {
    // The native AirPlay picker handles touches and VoiceOver across the whole row.
    return (
      <View style={row ? styles.row : styles.button}>
        {row && <View pointerEvents="none" accessibilityElementsHidden style={styles.caption}>{label}</View>}
        <OutputPickerView color={colors.secondary} activeColor={colors.accent} style={StyleSheet.absoluteFill} />
      </View>
    );
  }
  return (
    <Pressable
      accessibilityRole="button"
      accessibilityLabel={row ? "Audio output for this device" : "Audio output"}
      onPress={() => {
        onOpen?.();
        tapeMobileClient.showOutputSwitcher();
      }}
      style={({ pressed }) => [row ? styles.row : styles.button, pressed && styles.pressed]}
    >
      <View style={styles.button}>
        <SharedIcon name="speaker" size={18} color={colors.secondary} />
      </View>
      {label}
    </Pressable>
  );
}

const useStyles = makeStyles(colors => ({
  button: { width: 44, height: 44, alignItems: "center", justifyContent: "center" },
  row: { minHeight: 44, flexDirection: "row", alignItems: "center", paddingRight: 14, marginLeft: 22 },
  caption: { flex: 1, flexDirection: "row", alignItems: "center", paddingLeft: 44 },
  label: { flex: 1, color: colors.secondary, fontSize: 14 },
  pressed: { opacity: 0.6 },
}));
