import { useState } from "react";
import { ActivityIndicator, Pressable, ScrollView, StyleSheet, Text, TextInput, View } from "react-native";

import SharedIcon from "./SharedIcon";
import { ActionRow, MUTED, RED, SheetBack, SheetFrame, TEXT } from "./Sheet";
import { colors } from "./theme";
import { tapeMobileClient } from "@/src/tape/client";
import { charCount, MAX_TAG_NAME_CHARS, normalizeTagName, showFailure } from "@/src/tape/tags";
import type { TagDto } from "@/src/tape/types";

/**
 * The tags to choose from, under a "New tag…" row. With `checked`, a tap
 * toggles a tag of one track (`null` while its tags load); without, a tap
 * picks the tag.
 */
export function TagPickerView({
  title,
  subtitle,
  tags,
  checked,
  toggle,
  onBack,
  onPick,
  onNew,
}: {
  title: string;
  /** What the tags are for: the track or the album. */
  subtitle: string;
  tags: TagDto[];
  checked: ReadonlySet<string> | null;
  /** Whether a tap toggles a check, rather than picks. */
  toggle: boolean;
  onBack: () => void;
  onPick: (tag: TagDto) => void;
  onNew: () => void;
}) {
  // The tags of the track are not known yet: the rows wait.
  const loading = toggle && checked == null;
  return (
    <>
      <SheetBack title={title} onBack={onBack} />
      <View style={styles.subtitleRow}>
        <Text numberOfLines={1} style={[styles.muted, styles.subtitle]}>
          {subtitle}
        </Text>
        {loading ? <ActivityIndicator size="small" color={MUTED} /> : null}
      </View>
      <ActionRow icon={<SharedIcon name="plus" size={14} color={colors.accent} />} text="New tag…" onPress={onNew} />
      <ScrollView keyboardShouldPersistTaps="handled" style={loading && styles.dimmed}>
        {tags.length === 0 ? <Text style={[styles.muted, styles.empty]}>No tags yet.</Text> : null}
        {tags.map((tag) => {
          const on = checked?.has(tag.id) ?? false;
          return (
            <Pressable
              key={tag.id}
              accessibilityRole={toggle ? "checkbox" : "button"}
              accessibilityLabel={toggle ? tag.name : `Add to ${tag.name}`}
              accessibilityState={toggle ? { checked: on, disabled: loading } : undefined}
              disabled={loading}
              onPress={() => onPick(tag)}
              style={({ pressed }) => [styles.tagRow, pressed && styles.pressed]}
            >
              <SharedIcon name="tag" size={14} color={on ? colors.accent : MUTED} />
              <Text numberOfLines={1} style={[styles.tagName, on && { color: colors.accent }]}>
                {tag.name}
              </Text>
              {on ? <SharedIcon name="check" size={16} color={colors.accent} /> : null}
            </Pressable>
          );
        })}
      </ScrollView>
    </>
  );
}

/**
 * A page asking for some text: a tag's name or description. It checks what
 * the core checks (an empty name, a text too long, counted in characters as
 * the core counts them) and tells; a text that passes is handed to
 * `onSubmit`, which closes the page: a failure of the core comes later, in
 * the app's status.
 */
export function TextEntryView({
  title,
  message,
  initialValue = "",
  placeholder,
  submitLabel,
  multiline = false,
  maxLength,
  allowEmpty = false,
  normalize = normalizeTagName,
  onBack,
  onSubmit,
}: {
  title: string;
  message?: string;
  initialValue?: string;
  placeholder: string;
  submitLabel: string;
  multiline?: boolean;
  /** The most characters (code points) of the normalized text. */
  maxLength: number;
  /** Whether an empty text can be submitted (it clears). */
  allowEmpty?: boolean;
  /** The text as the core takes it. */
  normalize?: (text: string) => string;
  onBack: () => void;
  onSubmit: (text: string) => void;
}) {
  const [text, setText] = useState(initialValue);
  const [attempted, setAttempted] = useState(false);
  const value = normalize(text);
  const count = charCount(value);
  const problem =
    count > maxLength
      ? `Too long: ${count} of ${maxLength} characters.`
      : count === 0 && !allowEmpty
        ? "The name cannot be empty."
        : null;
  // An empty text is told once a submit was tried; a text too long at once.
  const shown = problem != null && (count > maxLength || attempted) ? problem : null;
  const submit = () => {
    if (problem != null) {
      setAttempted(true);
      return;
    }
    onSubmit(value);
  };
  return (
    <>
      <SheetBack title={title} onBack={onBack} />
      {message ? <Text style={styles.muted}>{message}</Text> : null}
      <TextInput
        accessibilityLabel={title}
        autoFocus
        multiline={multiline}
        placeholder={placeholder}
        placeholderTextColor="#566072"
        selectionColor={colors.accent}
        returnKeyType={multiline ? "default" : "done"}
        submitBehavior={multiline ? "newline" : "blurAndSubmit"}
        value={text}
        onChangeText={setText}
        onSubmitEditing={multiline ? undefined : submit}
        style={[styles.input, multiline && styles.multiline]}
      />
      {multiline ? (
        <Text
          accessibilityLabel={`${count} of ${maxLength} characters`}
          style={[styles.muted, styles.counter, count > maxLength && { color: RED }]}
        >
          {`${count} / ${maxLength}`}
        </Text>
      ) : null}
      {shown != null ? (
        <Text accessibilityRole="alert" style={[styles.muted, { color: RED }]}>
          {shown}
        </Text>
      ) : null}
      <View style={styles.buttons}>
        <Pressable
          accessibilityRole="button"
          accessibilityLabel="Cancel"
          onPress={onBack}
          style={({ pressed }) => [styles.button, pressed && styles.pressed]}
        >
          <Text style={styles.buttonText}>Cancel</Text>
        </Pressable>
        <Pressable
          accessibilityRole="button"
          accessibilityLabel={submitLabel}
          accessibilityState={{ disabled: problem != null }}
          disabled={problem != null}
          onPress={submit}
          style={({ pressed }) => [
            styles.button,
            styles.primary,
            problem != null && styles.disabled,
            pressed && styles.pressed,
          ]}
        >
          <Text style={[styles.buttonText, { color: colors.onAccent }]}>{submitLabel}</Text>
        </Pressable>
      </View>
    </>
  );
}

/** A sheet asking for the name of a new tag. */
export function NewTagSheet({ visible, onClose }: { visible: boolean; onClose: () => void }) {
  return (
    <SheetFrame visible={visible} onClose={onClose}>
      {visible ? (
        <TextEntryView
          title="New tag"
          placeholder="Tag name"
          submitLabel="Create"
          maxLength={MAX_TAG_NAME_CHARS}
          onBack={onClose}
          onSubmit={(name) => {
            tapeMobileClient.createTag(name).catch(showFailure);
            onClose();
          }}
        />
      ) : null}
    </SheetFrame>
  );
}

const styles = StyleSheet.create({
  muted: { color: MUTED, fontSize: 13 },
  subtitleRow: { alignItems: "center", flexDirection: "row", gap: 8 },
  subtitle: { flexShrink: 1 },
  dimmed: { opacity: 0.45 },
  empty: { paddingVertical: 12 },
  pressed: { opacity: 0.6 },
  disabled: { opacity: 0.4 },
  tagRow: {
    alignItems: "center",
    borderTopColor: "#262E3C",
    borderTopWidth: 1,
    flexDirection: "row",
    gap: 12,
    minHeight: 48,
  },
  tagName: { color: TEXT, flex: 1, fontSize: 15 },
  input: {
    backgroundColor: "#262E3C",
    borderRadius: 10,
    color: TEXT,
    fontSize: 16,
    marginTop: 4,
    minHeight: 46,
    paddingHorizontal: 12,
    paddingVertical: 10,
  },
  multiline: { maxHeight: 160, minHeight: 96, textAlignVertical: "top" },
  counter: { alignSelf: "flex-end" },
  buttons: { flexDirection: "row", gap: 10, justifyContent: "flex-end", marginTop: 8 },
  button: {
    alignItems: "center",
    backgroundColor: "#262E3C",
    borderRadius: 22,
    height: 44,
    justifyContent: "center",
    minWidth: 96,
    paddingHorizontal: 18,
  },
  primary: { backgroundColor: colors.accent },
  buttonText: { color: TEXT, fontSize: 15, fontWeight: "600" },
});
