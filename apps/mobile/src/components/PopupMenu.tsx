import { BlurView } from "expo-blur";
import { useCallback, useEffect, useRef, useState, type ReactNode } from "react";
import {
  Keyboard, Modal, Platform, Pressable, StyleSheet, useWindowDimensions, View,
  type AccessibilityRole,
  type AccessibilityState,
} from "react-native";
import Animated, {
  Easing, LinearTransition, useAnimatedProps, useAnimatedStyle, useSharedValue, withSpring, withTiming,
} from "react-native-reanimated";
import { useSafeAreaInsets } from "react-native-safe-area-context";
import { scheduleOnRN } from "react-native-worklets";

import { useKeyboardHeight } from "./Sheet";
import { Text } from "./Text";
import { fonts, makeStyles, useColors } from "./theme";

const MENU_WIDTH = 300;
const MARGIN = 12;
const CLOSE_MS = 120;
const BLUR = 20;

// iOS draws no blur under a parent made see-through.
const AnimatedBlurView = Animated.createAnimatedComponent(BlurView);

export type PopupAnchor = { x: number; y: number };

type PopupMenuProps = {
  anchor: PopupAnchor | null;
  align?: "anchor" | "right";
  cardKey?: string;
  keyboardMinHeight?: number;
  onClose: () => void;
  onBack?: () => void;
  onGone?: () => void;
  onDismiss?: () => void;
  children: ReactNode;
};

/** Keeps the card mounted until its close animation finishes. */
export function PopupMenu({
  anchor, align = "anchor", cardKey, keyboardMinHeight = 0,
  onClose, onBack = onClose, onGone, onDismiss, children,
}: PopupMenuProps) {
  const [shown, setShown] = useState(anchor);
  if (anchor != null && anchor !== shown) setShown(anchor);

  return (
    <Modal
      transparent
      animationType="none"
      statusBarTranslucent
      navigationBarTranslucent
      visible={shown != null}
      onRequestClose={onBack}
      onDismiss={onDismiss}
    >
      {shown != null ? (
        <PopupCard
          key={cardKey}
          anchor={shown}
          align={align}
          keyboardMinHeight={keyboardMinHeight}
          closing={anchor == null}
          onClose={onClose}
          onGone={() => {
            setShown(null);
            onGone?.();
          }}
        >
          {children}
        </PopupCard>
      ) : null}
    </Modal>
  );
}

function PopupCard({
  anchor, align, keyboardMinHeight, closing, onClose, onGone, children,
}: {
  anchor: PopupAnchor;
  align: "anchor" | "right";
  keyboardMinHeight: number;
  closing: boolean;
  onClose: () => void;
  onGone: () => void;
  children: ReactNode;
}) {
  const styles = useStyles();
  const colors = useColors();
  const window = useWindowDimensions();
  const insets = useSafeAreaInsets();
  const keyboard = useKeyboardHeight();

  // Pick the side on mount. Flex alignment anchors the card without measuring it.
  const top0 = insets.top + MARGIN;
  const bottom0 = window.height - Math.max(insets.bottom, keyboard) - MARGIN;
  const available = Math.max(0, bottom0 - top0);
  const [under] = useState(() => anchor.y <= (top0 + bottom0) / 2);

  // Lift a text page above the keyboard when it needs more room.
  const liftForKeyboard = under && keyboard > 0 && bottom0 - (anchor.y + MARGIN) < keyboardMinHeight;
  const alignBottom = !under || liftForKeyboard;
  const paddingTop = alignBottom ? 0 : Math.max(0, Math.min(available, anchor.y + MARGIN - top0));
  const paddingBottom = under ? 0 : Math.max(0, Math.min(available, bottom0 - (anchor.y - MARGIN)));
  const maxHeight = Math.max(0, available - paddingTop - paddingBottom);

  const minLeft = insets.left + MARGIN;
  const rightEdge = window.width - insets.right - MARGIN;
  const width = Math.min(MENU_WIDTH, Math.max(0, rightEdge - minLeft));
  const maxLeft = rightEdge - width;
  const left = align === "right" ? maxLeft
    : Math.max(minLeft, anchor.x <= maxLeft ? anchor.x : Math.min(anchor.x - width, maxLeft));
  const originX = width > 0 ? Math.round((Math.max(0, Math.min(width, anchor.x - left)) / width) * 100) : 100;

  const progress = useSharedValue(0);
  // Called once the menu is out; its latest, so that a render meanwhile does
  // not restart the animation.
  const gone = useRef(onGone);
  useEffect(() => {
    gone.current = onGone;
  });
  const finish = useCallback(() => gone.current(), []);
  useEffect(() => {
    if (closing) {
      progress.set(
        withTiming(0, { duration: CLOSE_MS, easing: Easing.in(Easing.quad) }, (finished) => {
          "worklet";
          if (finished) scheduleOnRN(finish);
        }),
      );
    } else {
      progress.set(withSpring(1, { damping: 22, stiffness: 320, mass: 0.7 }));
    }
  }, [closing, progress, finish]);

  const scrimStyle = useAnimatedStyle(() => ({ opacity: Math.min(progress.get(), 1) }));
  const blurProps = useAnimatedProps(() => ({ intensity: Math.min(progress.get(), 1) * BLUR }));
  const cardStyle = useAnimatedStyle(() => ({
    opacity: Math.min(progress.get() * 1.5, 1),
    transform: [{ scale: 0.85 + 0.15 * progress.get() }],
  }));

  return (
    <View style={StyleSheet.absoluteFill}>
      {Platform.OS === "ios" ? (
        <AnimatedBlurView animatedProps={blurProps} tint={colors.scheme} style={StyleSheet.absoluteFill} />
      ) : null}
      <Animated.View style={[StyleSheet.absoluteFill, scrimStyle]}>
        <Pressable
          accessibilityRole="button"
          accessibilityLabel="Close menu"
          style={[StyleSheet.absoluteFill, styles.scrim]}
          onPress={() => {
            Keyboard.dismiss();
            onClose();
          }}
        />
      </Animated.View>
      <View
        pointerEvents="box-none"
        style={[
          styles.slot,
          {
            top: top0,
            left,
            width,
            height: available,
            paddingTop,
            paddingBottom,
            justifyContent: alignBottom ? "flex-end" : "flex-start",
          },
        ]}
      >
        <Animated.View
          accessibilityViewIsModal
          pointerEvents={closing ? "none" : "auto"}
          layout={LinearTransition.duration(180)}
          style={[
            styles.card,
            { width, maxHeight, transformOrigin: `${originX}% ${alignBottom ? "100%" : "0%"}` },
            cardStyle,
          ]}
        >
          {children}
        </Animated.View>
      </View>
    </View>
  );
}

export function Item({
  icon,
  text,
  trailing,
  danger = false,
  disabled = false,
  onPress,
  accessibilityRole = "menuitem",
  accessibilityState,
}: {
  icon?: React.ReactNode;
  accessibilityRole?: AccessibilityRole;
  accessibilityState?: AccessibilityState;
  text: string;
  trailing?: React.ReactNode;
  danger?: boolean;
  disabled?: boolean;
  onPress: () => void;
}) {
  const styles = usePopupMenuStyles();
  return (
    <Pressable
      accessibilityRole={accessibilityRole}
      accessibilityState={{ ...accessibilityState, disabled }}
      disabled={disabled}
      onPress={onPress}
      style={({ pressed }) => [styles.item, pressed && styles.pressed, disabled && styles.disabled]}
    >
      <View style={styles.icon}>{icon}</View>
      <Text style={[styles.itemText, danger && styles.danger]}>{text}</Text>
      {trailing}
    </Pressable>
  );
}

export function Separator() {
  const styles = usePopupMenuStyles();
  return <View style={styles.separator} />;
}

export const usePopupMenuStyles = makeStyles((colors) => ({
  separator: { backgroundColor: colors.line, height: StyleSheet.hairlineWidth, marginVertical: 4 },
  item: { alignItems: "center", flexDirection: "row", gap: 14, minHeight: 50, paddingHorizontal: 16 },
  pressed: { backgroundColor: colors.active },
  disabled: { opacity: 0.4 },
  icon: { alignItems: "center", width: 20 },
  itemText: { color: colors.text, flex: 1, fontSize: 16 },
  danger: { color: colors.error },
  size: { color: colors.muted, fontFamily: fonts.mono, fontSize: 13 },
}));

const useStyles = makeStyles((colors) => ({
  // Light over the blur on iOS; the theme's own on Android, which has no blur.
  scrim: {
    backgroundColor: Platform.OS !== "ios" ? colors.scrim
      : colors.scheme === "dark" ? "rgba(0, 0, 0, 0.3)" : "rgba(26, 20, 16, 0.1)",
  },
  slot: {
    position: "absolute",
  },
  card: {
    flexShrink: 1,
    paddingVertical: 6,
    borderRadius: 14,
    borderWidth: StyleSheet.hairlineWidth,
    borderColor: colors.lineStrong,
    backgroundColor: colors.surface,
    overflow: "hidden",
    shadowColor: "#000",
    shadowOpacity: colors.scheme === "dark" ? 0.5 : 0.18,
    shadowRadius: 24,
    shadowOffset: { width: 0, height: 10 },
    elevation: 12,
  },
}));
