import type { ComponentProps } from "react";
import { Text as NativeText, TextInput as NativeTextInput, StyleSheet } from "react-native";

import { fonts } from "./theme";

/**
 * React Native's `Text` and `TextInput` in the app's font. React Native has
 * no default font to set, so every text of the app goes through these.
 */
export function Text({ style, ...props }: ComponentProps<typeof NativeText>) {
  return <NativeText {...props} style={[styles.sans, style]} />;
}

export function TextInput({ style, ...props }: ComponentProps<typeof NativeTextInput>) {
  return <NativeTextInput {...props} style={[styles.sans, style]} />;
}

const styles = StyleSheet.create({ sans: { fontFamily: fonts.sans } });
