import React from "react";
import { Pressable, StyleSheet, Switch, View } from "react-native";

import SharedIcon, { type SharedIconName } from "./SharedIcon";
import { Text } from "./Text";
import { makeStyles, useColors } from "./theme";

/**
 * The pieces of the settings pages, as the desktop's settings: titled
 * sections, each a group of rows with the setting's name at the left and its
 * control at the right.
 */
export function Section({
  title,
  icon,
  footer,
  children,
}: {
  title: string;
  /** The desktop page's icon, for a section that is one of its pages. */
  icon?: SharedIconName;
  /** Under the group: what it does, or what stopped. */
  footer?: React.ReactNode;
  children: React.ReactNode;
}) {
  const styles = useStyles();
  const colors = useColors();
  const rows = React.Children.toArray(children).filter(Boolean);
  return (
    <View style={styles.section}>
      <View style={styles.titleRow}>
        {icon ? <SharedIcon name={icon} size={14} color={colors.muted} /> : null}
        <Text accessibilityRole="header" style={styles.title}>{title}</Text>
      </View>
      <View style={styles.group}>
        {rows.map((row, index) => (
          <View key={index} style={index > 0 && styles.separated}>{row}</View>
        ))}
      </View>
      {footer != null ? (typeof footer === "string" ? <Text style={styles.footer}>{footer}</Text> : footer) : null}
    </View>
  );
}

/** A setting's name, what it does when that is not plain, then its control. */
export function Row({
  label,
  detail,
  children,
}: {
  label: string;
  detail?: string;
  children?: React.ReactNode;
}) {
  const styles = useStyles();
  return (
    <View style={styles.row}>
      <Label label={label} detail={detail} />
      {children}
    </View>
  );
}

/** A setting whose control is below its name: a choice too wide to sit beside it. */
export function StackedRow({ label, detail, children }: { label: string; detail?: string; children: React.ReactNode }) {
  const styles = useStyles();
  return (
    <View style={[styles.row, styles.stacked]}>
      <Label label={label} detail={detail} />
      {children}
    </View>
  );
}

/** A row that opens a page. */
export function LinkRow({
  label,
  icon,
  detail,
  hint,
  onPress,
}: {
  label: string;
  /** The desktop page's icon. */
  icon?: SharedIconName;
  detail?: string;
  hint?: string;
  onPress: () => void;
}) {
  const styles = useStyles();
  const colors = useColors();
  return (
    <Pressable
      accessibilityRole="button"
      accessibilityLabel={detail ? `${label}, ${detail}` : label}
      accessibilityHint={hint}
      onPress={onPress}
      style={({ pressed }) => [styles.row, pressed && styles.pressed]}
    >
      {icon ? <SharedIcon name={icon} size={20} color={colors.secondary} /> : null}
      <Label label={label} detail={detail} />
      <SharedIcon name="chevron" size={16} color={colors.faint} />
    </Pressable>
  );
}

/** A setting that is on or off. */
export function SwitchRow({
  label,
  detail,
  value,
  onChange,
}: {
  label: string;
  detail?: string;
  value: boolean;
  onChange: (value: boolean) => void;
}) {
  const colors = useColors();
  return (
    <Row label={label} detail={detail}>
      <Switch
        accessibilityLabel={label}
        value={value}
        onValueChange={onChange}
        trackColor={{ true: colors.accent, false: colors.active }}
      />
    </Row>
  );
}

/** One choice among a few, side by side. */
export function Segmented<T extends string | number>({
  label,
  options,
  value,
  onChange,
}: {
  /** What is chosen, for screen readers. */
  label: string;
  options: { value: T; label: string }[];
  value: T;
  onChange: (value: T) => void;
}) {
  const styles = useStyles();
  return (
    <View accessibilityRole="radiogroup" accessibilityLabel={label} style={styles.segments}>
      {options.map((option, index) => {
        const chosen = option.value === value;
        return (
          <Pressable
            key={String(option.value)}
            accessibilityRole="radio"
            accessibilityState={{ checked: chosen }}
            onPress={() => onChange(option.value)}
            style={[styles.segment, index > 0 && styles.segmentSeparated, chosen && styles.segmentOn]}
          >
            <Text numberOfLines={1} style={[styles.segmentText, chosen && styles.segmentTextOn]}>{option.label}</Text>
          </Pressable>
        );
      })}
    </View>
  );
}

/**
 * Things to turn on or off, side by side from the left, wrapping, as the
 * desktop's: on, a check, an accent outline and tint; off, an outline only.
 * `detail` follows the label, smaller (a size).
 */
export function ToggleChips({
  items,
}: {
  items: { key: string; label: string; detail?: string; on: boolean; onPress: () => void }[];
}) {
  const styles = useStyles();
  const colors = useColors();
  return (
    <View style={styles.chips}>
      {items.map((item) => (
        <Pressable
          key={item.key}
          accessibilityRole="checkbox"
          accessibilityState={{ checked: item.on }}
          accessibilityLabel={item.detail ? `${item.label}, ${item.detail}` : item.label}
          onPress={item.onPress}
          style={({ pressed }) => [
            styles.chip,
            item.on && { backgroundColor: `${colors.accent}38`, borderColor: colors.accent },
            pressed && styles.pressed,
          ]}
        >
          {item.on ? <SharedIcon name="check" size={12} color={colors.text} /> : null}
          <Text style={[styles.chipText, item.on && styles.chipTextOn]}>{item.label}</Text>
          {item.detail ? <Text style={[styles.chipDetail, item.on && styles.chipDetailOn]}>{item.detail}</Text> : null}
        </Pressable>
      ))}
    </View>
  );
}

function Label({ label, detail }: { label: string; detail?: string }) {
  const styles = useStyles();
  return (
    <View style={styles.label}>
      <Text style={styles.labelText}>{label}</Text>
      {detail ? <Text style={styles.detail}>{detail}</Text> : null}
    </View>
  );
}

const useStyles = makeStyles((colors) => ({
  section: { gap: 8 },
  titleRow: { alignItems: "center", flexDirection: "row", gap: 6, paddingHorizontal: 4 },
  title: { color: colors.muted, fontSize: 13, fontWeight: "600" },
  group: {
    backgroundColor: colors.surface,
    borderColor: colors.line,
    borderRadius: 12,
    borderWidth: StyleSheet.hairlineWidth,
    overflow: "hidden",
  },
  separated: { borderTopColor: colors.line, borderTopWidth: StyleSheet.hairlineWidth },
  footer: { color: colors.muted, fontSize: 13, paddingHorizontal: 4 },
  row: { alignItems: "center", flexDirection: "row", gap: 12, minHeight: 52, paddingHorizontal: 16, paddingVertical: 10 },
  stacked: { alignItems: "stretch", flexDirection: "column" },
  pressed: { backgroundColor: colors.active },
  label: { flex: 1, gap: 2, minWidth: 0 },
  labelText: { color: colors.text, fontSize: 16 },
  detail: { color: colors.muted, fontSize: 13 },
  segments: { borderColor: colors.lineStrong, borderRadius: 4, borderWidth: 1, flexDirection: "row", overflow: "hidden" },
  segment: { alignItems: "center", borderLeftColor: colors.lineStrong, flex: 1, justifyContent: "center", minHeight: 34, paddingHorizontal: 8 },
  segmentSeparated: { borderLeftWidth: 1 },
  segmentOn: { backgroundColor: colors.accent },
  segmentText: { color: colors.secondary, fontSize: 14, fontWeight: "500" },
  segmentTextOn: { color: colors.onAccent, fontWeight: "700" },
  chips: { flexDirection: "row", flexWrap: "wrap", gap: 6 },
  chip: { alignItems: "center", borderColor: colors.lineStrong, borderRadius: 4, borderWidth: 1, flexDirection: "row", gap: 6, minHeight: 34, paddingHorizontal: 10 },
  chipText: { color: colors.muted, fontSize: 15 },
  chipTextOn: { color: colors.text },
  chipDetail: { color: colors.faint, fontSize: 12, fontVariant: ["tabular-nums"] },
  chipDetailOn: { color: colors.secondary },
}));
