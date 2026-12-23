import { useRouter } from "expo-router";
import { Pressable, View } from "react-native";

import { receiveMusic } from "@/src/tape/share";
import { useDevices } from "@/src/tape/useAppSnapshot";
import { act } from "./Downloads";
import SharedIcon from "./SharedIcon";
import { Text } from "./Text";
import { makeStyles, useColors } from "./theme";

/**
 * Home of a library without music. A phone cannot import: it says that a
 * computer does, and leads to pairing one, unless the library has one already.
 */
export default function EmptyLibrary() {
  const colors = useColors();
  const styles = useStyles();
  const router = useRouter();
  const computer = useDevices().find(({ thisDevice, platform }) =>
    !thisDevice && (platform === "linux" || platform === "macOs" || platform === "windows"));
  return (
    <View style={styles.empty}>
      <SharedIcon name="waveform" size={32} color={colors.faint} />
      <Text accessibilityRole="header" style={styles.heading}>Your library is empty</Text>
      <Text style={styles.text}>
        {computer
          ? `To import your music files, use Tape on ${computer.name}. They will then show up here.`
          : "To import your music files, use Tape on a computer and add it to this library."}
      </Text>
      <View style={styles.buttons}>
        {computer ? null : (
          <Pressable
            accessibilityRole="button"
            // Over Settings, which its back button goes to.
            onPress={() => router.push("/settings/library-info", { withAnchor: true })}
            style={({ pressed }) => [styles.button, styles.primary, pressed && styles.pressed]}
          >
            <SharedIcon name="plus" size={18} color={colors.onAccent} />
            <Text style={[styles.label, styles.primaryLabel]}>Add a computer</Text>
          </Pressable>
        )}
        <Pressable
          accessibilityRole="button"
          onPress={() => act(() => receiveMusic(router))}
          style={({ pressed }) => [styles.button, pressed && styles.pressed]}
        >
          <SharedIcon name="broadcast" size={18} color={colors.text} />
          <Text style={styles.label}>Receive music</Text>
        </Pressable>
      </View>
      <Text style={styles.hint}>Receive music is for tracks someone nearby gives you.</Text>
    </View>
  );
}

const useStyles = makeStyles((colors) => ({
  empty: { flex: 1, alignItems: "center", justifyContent: "center", gap: 12, padding: 24 },
  heading: { color: colors.text, fontSize: 16, fontWeight: "600" },
  text: { color: colors.muted, fontSize: 14, textAlign: "center" },
  hint: { color: colors.muted, fontSize: 12, textAlign: "center" },
  // As wide as each other.
  buttons: { gap: 10, marginTop: 8 },
  button: {
    flexDirection: "row", alignItems: "center", justifyContent: "center", gap: 8,
    minHeight: 48, paddingHorizontal: 20, borderRadius: 24, borderWidth: 1, borderColor: colors.lineStrong,
  },
  primary: { backgroundColor: colors.accent, borderColor: colors.accent },
  label: { color: colors.text, fontSize: 16, fontWeight: "600" },
  primaryLabel: { color: colors.onAccent },
  pressed: { opacity: 0.6 },
}));
