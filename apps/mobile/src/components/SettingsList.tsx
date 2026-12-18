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
      {options.map((option) => {
        const chosen = option.value === value;
        return (
          <Pressable
            key={String(option.value)}
            accessibilityRole="radio"
            accessibilityState={{ checked: chosen }}
            onPress={() => onChange(option.value)}
            style={[styles.segment, chosen && styles.segmentOn]}
          >
            <Text numberOfLines={1} style={[styles.segmentText, chosen && styles.segmentTextOn]}>{option.label}</Text>
          </Pressable>
        );
      })}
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
  segments: { backgroundColor: colors.raised, borderRadius: 9, flexDirection: "row", padding: 2 },
  segment: { alignItems: "center", borderRadius: 7, flex: 1, justifyContent: "center", minHeight: 34, paddingHorizontal: 8 },
  segmentOn: { backgroundColor: colors.background, borderColor: colors.lineStrong, borderWidth: StyleSheet.hairlineWidth },
  segmentText: { color: colors.secondary, fontSize: 14, fontWeight: "500" },
  segmentTextOn: { color: colors.text, fontWeight: "600" },
}));
