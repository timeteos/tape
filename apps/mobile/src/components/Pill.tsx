import { Pressable, StyleSheet, Text } from "react-native";
import SharedIcon, { type SharedIconName } from "./SharedIcon";
import { colors } from "./theme";

/** A labelled button with an icon; `primary` fills it with the accent. */
export default function Pill({
  icon,
  label,
  onPress,
  disabled = false,
  primary = false,
}: {
  icon: SharedIconName;
  label: string;
  onPress: () => void;
  disabled?: boolean;
  primary?: boolean;
}) {
  const tint = primary ? colors.onAccent : colors.text;
  return (
    <Pressable
      accessibilityRole="button"
      accessibilityLabel={label}
      disabled={disabled}
      onPress={onPress}
      style={({ pressed }) => [
        styles.pill,
        primary && styles.primary,
        disabled && styles.disabled,
        pressed && styles.pressed,
      ]}
    >
      <SharedIcon name={icon} size={16} color={tint} />
      <Text style={[styles.text, { color: tint }]}>{label}</Text>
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
  primary: { backgroundColor: colors.accent },
  text: { fontSize: 14, fontWeight: "600" },
  disabled: { opacity: 0.35 },
  pressed: { opacity: 0.65 },
});
