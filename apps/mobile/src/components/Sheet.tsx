import React, { useEffect, useState } from "react";
import { Keyboard, KeyboardAvoidingView, Modal, Platform, Pressable, ScrollView, View } from "react-native";
import { Text } from "./Text";
import { useSafeAreaInsets } from "react-native-safe-area-context";

import SharedIcon from "./SharedIcon";
import { makeStyles } from "./theme";

/** The sheet's side margin: its pages have the rest of the screen's width. */
const SHEET_PADDING = 16;

/** The keyboard's height while it is on screen, else 0. */
export function useKeyboardHeight() {
  const [height, setHeight] = useState(0);
  useEffect(() => {
    const ios = Platform.OS === "ios";
    const show = Keyboard.addListener(ios ? "keyboardWillShow" : "keyboardDidShow", (event) =>
      setHeight(event.endCoordinates.height),
    );
    const hide = Keyboard.addListener(ios ? "keyboardWillHide" : "keyboardDidHide", () => setHeight(0));
    return () => {
      show.remove();
      hide.remove();
    };
  }, []);
  return height;
}

/**
 * A bottom sheet over a dimmed screen: a grab handle, then `children`. The
 * sheet is at most 85% of the screen high and rises above the keyboard; it
 * clears the bottom safe area, which the keyboard covers while it is shown.
 * Its content scrolls, unless `ownScroll`: a page with a list that scrolls
 * itself under a header that stays.
 */
export function SheetFrame({
  visible = true,
  ownScroll = false,
  fixedHeight,
  onClose,
  children,
}: {
  visible?: boolean;
  ownScroll?: boolean;
  /** Fixes the sheet's height so live updates do not make it jump. */
  fixedHeight?: number;
  /** Closes the sheet: the dimmed screen, and the system's back button. */
  onClose: () => void;
  children: React.ReactNode;
}) {
  const styles = useStyles();
  const insets = useSafeAreaInsets();
  const keyboard = useKeyboardHeight() > 0;
  return (
    <Modal animationType="slide" transparent visible={visible} onRequestClose={onClose}>
      <KeyboardAvoidingView style={styles.fill} behavior="padding">
        <Pressable accessibilityRole="button" accessibilityLabel="Close" style={styles.dim} onPress={onClose} />
        <View
          style={[
            styles.sheet,
            fixedHeight != null && { height: fixedHeight },
            { paddingBottom: 16 + (keyboard ? 0 : insets.bottom) },
          ]}
        >
          <View style={styles.grab} />
          {ownScroll ? (
            <View style={[styles.page, fixedHeight != null && styles.pageFixed]}>{children}</View>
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
  const styles = useStyles();
  return (
    <Text accessibilityRole="header" numberOfLines={1} style={styles.title}>
      {children}
    </Text>
  );
}

/** The title of a page of the sheet, beside the button back to the page before. */
export function SheetBack({ title, onBack }: { title: string; onBack: () => void }) {
  const styles = useStyles();
  return (
    <View style={styles.backRow}>
      <Pressable
        accessibilityRole="button"
        accessibilityLabel={`Back from ${title}`}
        onPress={onBack}
        style={({ pressed }) => [styles.backButton, pressed && styles.pressed]}
      >
        <View style={{ transform: [{ rotate: "180deg" }] }}>
          <SharedIcon name="chevron" size={18} />
        </View>
      </Pressable>
      <Text accessibilityRole="header" numberOfLines={1} style={[styles.title, styles.backTitle]}>
        {title}
      </Text>
    </View>
  );
}

const useStyles = makeStyles((colors) => ({
  fill: { flex: 1 },
  dim: { flex: 1, backgroundColor: colors.scrim },
  sheet: {
    backgroundColor: colors.surface,
    borderTopLeftRadius: 16,
    borderTopRightRadius: 16,
    maxHeight: "85%",
    paddingHorizontal: SHEET_PADDING,
    paddingTop: 8,
  },
  scroll: { flexGrow: 0, flexShrink: 1 },
  page: { gap: 4, flexShrink: 1 },
  pageFixed: { flex: 1 },
  grab: { alignSelf: "center", backgroundColor: colors.lineStrong, borderRadius: 2, height: 4, marginBottom: 10, width: 34 },
  title: { color: colors.text, fontSize: 16, fontWeight: "700", marginBottom: 6 },
  backRow: { alignItems: "center", flexDirection: "row", gap: 2, marginBottom: 6 },
  backButton: { alignItems: "center", height: 44, justifyContent: "center", marginLeft: -10, width: 44 },
  backTitle: { flex: 1, marginBottom: 0 },
  pressed: { opacity: 0.6 },
}));
