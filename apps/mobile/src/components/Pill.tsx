import { Pressable, StyleSheet, Text } from "react-native";
import SharedIcon, { type SharedIconName } from "./SharedIcon";
import { colors } from "./theme";

/** A labelled button with an icon. */
export default function Pill({
  icon,
  label,
  onPress,
}: {
  icon: SharedIconName;
  label: string;
  onPress: () => void;
}) {
  return (
    <Pressable
      accessibilityRole="button"
      accessibilityLabel={label}
      onPress={onPress}
      style={({ pressed }) => [styles.pill, pressed && styles.pressed]}
    >
      <SharedIcon name={icon} size={16} color={colors.text} />
      <Text style={styles.text}>{label}</Text>
    </Pressable>
  );
}

const styles = StyleSheet.create({
  pill: {
    flexDirection: "row",
    alignItems: "center",
    gap: 6,
    height: 40,
    paddingLeft: 14,
    paddingRight: 18,
    borderRadius: 20,
    backgroundColor: colors.raised,
  },
  text: { color: colors.text, fontSize: 14, fontWeight: "600" },
  pressed: { opacity: 0.65 },
});
