import React, { useEffect, useState } from "react";
import {
  Keyboard,
  KeyboardAvoidingView,
  Modal,
  Platform,
  Pressable,
  ScrollView,
  StyleSheet,
  Text,
  View,
} from "react-native";
import { useSafeAreaInsets } from "react-native-safe-area-context";

import SharedIcon from "./SharedIcon";

export const TEXT = "#F4F7F5";
export const MUTED = "#8A95A8";
export const RED = "#EF8080";
/** The sheet's side margin: its pages have the rest of the screen's width. */
export const SHEET_PADDING = 16;

/** Whether the keyboard is on screen. */
function useKeyboardShown() {
  const [shown, setShown] = useState(false);
  useEffect(() => {
    const ios = Platform.OS === "ios";
    const show = Keyboard.addListener(ios ? "keyboardWillShow" : "keyboardDidShow", () => setShown(true));
    const hide = Keyboard.addListener(ios ? "keyboardWillHide" : "keyboardDidHide", () => setShown(false));
    return () => {
      show.remove();
      hide.remove();
    };
  }, []);
  return shown;
}

/**
 * A bottom sheet over a dimmed screen: a grab handle, then `children`. The
 * sheet is at most 85% of the screen high and rises above the keyboard; it
 * clears the bottom safe area, which the keyboard covers while it is shown.
 * Its content scrolls, unless `ownScroll`: a page with a list that scrolls
 * itself under a header that stays. A `tall` sheet is never shorter than 70%
 * of the screen, for a page of tiles to choose from.
 */
export function SheetFrame({
  visible = true,
  ownScroll = false,
  tall = false,
  onClose,
  onBack,
  children,
}: {
  visible?: boolean;
  ownScroll?: boolean;
  tall?: boolean;
  /** Closes the sheet: the dimmed screen. */
  onClose: () => void;
  /** What the system's back button does, when it is not closing the sheet: go back a page. */
  onBack?: () => void;
  children: React.ReactNode;
}) {
  const insets = useSafeAreaInsets();
  const keyboard = useKeyboardShown();
  return (
    <Modal animationType="slide" transparent visible={visible} onRequestClose={onBack ?? onClose}>
      <KeyboardAvoidingView style={styles.fill} behavior="padding">
        <Pressable accessibilityRole="button" accessibilityLabel="Close" style={styles.dim} onPress={onClose} />
        <View style={[styles.sheet, tall && styles.tall, { paddingBottom: 16 + (keyboard ? 0 : insets.bottom) }]}>
          <View style={styles.grab} />
          {ownScroll ? (
            <View style={[styles.page, tall && styles.fillPage]}>{children}</View>
          ) : (
            <ScrollView
              keyboardShouldPersistTaps="handled"
              style={styles.scroll}
              contentContainerStyle={styles.page}
            >
              {children}
            </ScrollView>
          )}
        </View>
      </KeyboardAvoidingView>
    </Modal>
  );
}

/** The sheet's title: what its actions are about. */
export function SheetTitle({ children }: { children: React.ReactNode }) {
  return (
    <Text accessibilityRole="header" numberOfLines={1} style={styles.title}>
      {children}
    </Text>
  );
}

/** The title of a page of the sheet, beside the button back to the page before. */
export function SheetBack({ title, onBack }: { title: string; onBack: () => void }) {
  return (
    <View style={styles.backRow}>
      <Pressable
        accessibilityRole="button"
        accessibilityLabel={`Back from ${title}`}
        onPress={onBack}
        style={({ pressed }) => [styles.backButton, pressed && styles.pressed]}
      >
        <View style={{ transform: [{ rotate: "180deg" }] }}>
          <SharedIcon name="chevron" size={18} color={TEXT} />
        </View>
      </Pressable>
      <Text accessibilityRole="header" numberOfLines={1} style={[styles.title, styles.backTitle]}>
        {title}
      </Text>
    </View>
  );
}

/** One action of a sheet. */
export function ActionRow({
  icon,
  text,
  detail,
  danger = false,
  onPress,
}: {
  icon: React.ReactNode;
  text: string;
  detail?: string;
  danger?: boolean;
  onPress: () => void;
}) {
  return (
    <Pressable
      accessibilityRole="button"
      accessibilityLabel={detail ? `${text}, ${detail}` : text}
      onPress={onPress}
      style={({ pressed }) => [styles.action, pressed && styles.pressed]}
    >
      {icon}
      <Text style={[styles.actionText, danger && { color: RED }]}>{text}</Text>
      {detail ? <Text style={[styles.muted, styles.detail]}>{detail}</Text> : null}
    </Pressable>
  );
}

const styles = StyleSheet.create({
  fill: { flex: 1 },
  dim: { flex: 1, backgroundColor: "rgba(0, 0, 0, 0.6)" },
  sheet: {
    backgroundColor: "#1C2330",
    borderTopLeftRadius: 16,
    borderTopRightRadius: 16,
    maxHeight: "85%",
    paddingHorizontal: SHEET_PADDING,
    paddingTop: 8,
  },
  tall: { minHeight: "70%" },
  scroll: { flexGrow: 0, flexShrink: 1 },
  page: { gap: 4, flexShrink: 1 },
  fillPage: { flexGrow: 1 },
  grab: { alignSelf: "center", backgroundColor: "#3A4558", borderRadius: 2, height: 4, marginBottom: 10, width: 34 },
  title: { color: TEXT, fontSize: 16, fontWeight: "700", marginBottom: 6 },
  backRow: { alignItems: "center", flexDirection: "row", gap: 2, marginBottom: 6 },
  backButton: { alignItems: "center", height: 44, justifyContent: "center", marginLeft: -10, width: 44 },
  backTitle: { flex: 1, marginBottom: 0 },
  pressed: { opacity: 0.6 },
  muted: { color: MUTED, fontSize: 13 },
  detail: { marginLeft: "auto" },
  action: {
    alignItems: "center",
    borderTopColor: "#262E3C",
    borderTopWidth: 1,
    flexDirection: "row",
    gap: 12,
    minHeight: 48,
  },
  actionText: { color: TEXT, fontSize: 15 },
});
