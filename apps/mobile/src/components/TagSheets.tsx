import { useState } from "react";
import { Pressable, View } from "react-native";
import { Text, TextInput } from "./Text";

import { SheetBack } from "./Sheet";
import { MAX_TAG_NAME_CHARS, normalizeTagName, useTagText } from "@/src/tape/tags";
import { makeStyles, useColors } from "./theme";

/**
 * The New tag sheet's page: a name, checked as the core checks it (an empty
 * name is told once Create was tried, a name too long at once). A name that
 * passes goes to `onSubmit`, which closes the sheet: a failure of the core
 * comes later, in the app's status.
 */
export function NewTagView({ onBack, onSubmit }: { onBack: () => void; onSubmit: (name: string) => void }) {
  const colors = useColors();
  const styles = useStyles();
  const { text, setText, value, problem, tooLong } = useTagText({
    maxLength: MAX_TAG_NAME_CHARS,
    normalize: normalizeTagName,
  });
  const [attempted, setAttempted] = useState(false);
  const shown = problem != null && (tooLong || attempted) ? problem : null;
  const submit = () => {
    if (problem != null) setAttempted(true);
    else onSubmit(value);
  };
  return (
    <>
      <SheetBack title="New tag" onBack={onBack} />
      <TextInput
        accessibilityLabel="New tag"
        autoFocus
        placeholder="Tag name"
        placeholderTextColor={colors.faint}
        selectionColor={colors.accent}
        returnKeyType="done"
        submitBehavior="blurAndSubmit"
        value={text}
        onChangeText={setText}
        onSubmitEditing={submit}
        style={styles.input}
      />
      {shown != null ? (
        <Text accessibilityRole="alert" style={[styles.muted, { color: colors.error }]}>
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
          accessibilityLabel="Create"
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
          <Text style={[styles.buttonText, { color: colors.onAccent }]}>Create</Text>
        </Pressable>
      </View>
    </>
  );
}

const useStyles = makeStyles((colors) => ({
  muted: { color: colors.muted, fontSize: 13 },
  pressed: { opacity: 0.6 },
  disabled: { opacity: 0.4 },
  input: {
    backgroundColor: colors.line,
    borderRadius: 10,
    color: colors.text,
    fontSize: 16,
    marginTop: 4,
    minHeight: 46,
    paddingHorizontal: 12,
    paddingVertical: 10,
  },
  buttons: { flexDirection: "row", gap: 10, justifyContent: "flex-end", marginTop: 8 },
  button: {
    alignItems: "center",
    backgroundColor: colors.line,
    borderRadius: 22,
    height: 44,
    justifyContent: "center",
    minWidth: 96,
    paddingHorizontal: 18,
  },
  primary: { backgroundColor: colors.accent },
  buttonText: { color: colors.text, fontSize: 15, fontWeight: "600" },
}));
