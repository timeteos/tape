import { type ComponentRef, useRef, useState } from "react";
import { ActivityIndicator, KeyboardAvoidingView, Platform, Pressable, ScrollView, useWindowDimensions, View } from "react-native";
import { Text, TextInput } from "@/src/components/Text";
import SharedIcon from "@/src/components/SharedIcon";
import { useSafeAreaInsets } from "react-native-safe-area-context";
import { tapeMobileClient } from "@/src/tape/client";
import type { SetupActivityDto, SetupErrorDto } from "@/src/tape/types";
import { errorMessage, useAppSnapshot } from "@/src/tape/useAppSnapshot";
import { fonts, makeStyles, useColors } from "@/src/components/theme";

const CODE_BLOCK_LENGTH = 4;
const CODE_FONT_SIZE = 20;
const CODE_PADDING = 4;
const CODE_BORDER = 1;
const CODE_CARET_SPACE = 2;
// IBM Plex Mono advances by 600 units per 1000-unit em.
const CODE_GLYPH_WIDTH = 0.6;

/** "4 000" style grouping is locale work Hermes may lack: group by hand. */
const grouped = (count: number) => String(count).replace(/\B(?=(\d{3})+(?!\d))/g, ",");

/** What the setup is doing, in words, and how far along when it is known. */
function describe(activity: SetupActivityDto): { title: string; detail: string | null; progress: number | null } {
  switch (activity.kind) {
    case "pairing":
      return { title: "Pairing…", detail: "Keep both devices on the same network.", progress: null };
    case "syncing":
      return activity.toReceive > 0
        ? {
            title: "Getting your library ready…",
            detail: `${grouped(activity.received)} of ${grouped(activity.toReceive)} changes received`,
            progress: Math.min(1, activity.received / activity.toReceive),
          }
        : { title: "Getting your library ready…", detail: null, progress: null };
    case "synced":
    case "opening":
      return { title: "Getting your library ready…", detail: "Opening your library…", progress: null };
    case "idle":
      return { title: "", detail: null, progress: null };
  }
}

export default function SetupScreen() {
  const colors = useColors();
  const styles = useStyles();
  const insets = useSafeAreaInsets();
  const { fontScale } = useWindowDimensions();
  const codeBoxWidth = Math.ceil(CODE_FONT_SIZE * fontScale * CODE_GLYPH_WIDTH * CODE_BLOCK_LENGTH)
    + 2 * (CODE_PADDING + CODE_BORDER) + CODE_CARET_SPACE;
  const [blocks, setBlocks] = useState(["", "", ""]);
  const inputs = useRef<(ComponentRef<typeof TextInput> | null)[]>([]);
  const code = blocks.join("");
  const codeComplete = blocks.every((block) => block.length === CODE_BLOCK_LENGTH);

  const [error, setError] = useState<SetupErrorDto | null>(null);
  const [dismissed, setDismissed] = useState(false);

  // Joining finishes asynchronously in tape-app: the setup activity
  // and the outcome are pushed. The request is over when a state arrives after
  // it with nothing running; an error with it is the failure, none means the
  // library is opening (the root layout then leaves this screen). Never wait
  // in the error state: its commands fail.
  const { state, pushes, error: readError } = useAppSnapshot();
  const inError = state?.state === "error";
  const pushedNotice: SetupErrorDto | null = state == null
    ? readError != null
      ? { title: "Something went wrong", detail: readError, wrongCode: false }
      : null
    : state.state === "setup"
      ? state.app.error
      : state.state === "error" && state.app.lastError != null
        ? { title: "Startup error", detail: state.app.lastError, wrongCode: false }
        : null;
  const activity: SetupActivityDto = state?.state === "setup" ? state.app.activity : { kind: "idle" };
  const idle = activity.kind === "idle";
  const [asked, setAsked] = useState<{ pushes: number; started: boolean } | null>(null);
  const answered = asked != null && pushes > asked.pushes && idle;
  if (asked != null) {
    if (inError || (answered && pushedNotice != null)) setAsked(null);
    else if (!idle && !asked.started) setAsked({ ...asked, started: true });
  }
  const waiting = asked != null && !inError && !(answered && pushedNotice != null);
  const busy = !inError && (!idle || waiting);
  const visiblePushed = dismissed && !inError ? null : pushedNotice;
  const shownNotice = error ?? (busy ? null : visiblePushed);
  const wrongCode = shownNotice?.wrongCode ?? false;

  const updateBlock = (index: number, text: string) => {
    const value = text.toUpperCase().replace(/[^A-Z0-9]/g, "").slice(0, (3 - index) * CODE_BLOCK_LENGTH);
    if (error != null) setError(null);
    if (pushedNotice != null && !dismissed) setDismissed(true);
    setBlocks((previous) => {
      const next = [...previous];
      next[index] = value.slice(0, CODE_BLOCK_LENGTH);
      for (let offset = CODE_BLOCK_LENGTH; offset < value.length; offset += CODE_BLOCK_LENGTH) {
        next[index + offset / CODE_BLOCK_LENGTH] = value.slice(offset, offset + CODE_BLOCK_LENGTH);
      }
      return next;
    });
    if (value.length >= CODE_BLOCK_LENGTH && index < 2) {
      inputs.current[Math.min(index + Math.floor(value.length / CODE_BLOCK_LENGTH), 2)]?.focus();
    }
  };

  const request = async (action: () => Promise<void>) => {
    if (busy) return;
    setError(null); setDismissed(false); setAsked({ pushes, started: false });
    try { await action(); }
    catch (cause) {
      setError({ title: "Couldn't join library", detail: errorMessage(cause), wrongCode: false });
      setAsked(null);
    }
  };
  const join = () => {
    if (!codeComplete) {
      setError({
        title: "Incomplete pairing code",
        detail: "Type all 12 characters shown on the other device.",
        wrongCode: true,
      });
      return;
    }
    void request(() => tapeMobileClient.joinLibrary(code.trim()));
  };

  const progress = describe(activity);
  // Nothing running, the request answered without an error: opening.
  if (idle && asked != null && asked.started) progress.title = "Opening your library…";

  return (
    <KeyboardAvoidingView style={styles.screen} behavior={Platform.OS === "ios" ? "padding" : "height"}>
    <ScrollView contentContainerStyle={[styles.content, { paddingBottom: 28 + insets.bottom }]} keyboardShouldPersistTaps="handled">
      {inError ? (
        <Text accessibilityRole="header" style={styles.title}>Tape cannot open your library</Text>
      ) : busy ? (
        <View style={styles.activity} accessible accessibilityLiveRegion="polite"
          accessibilityLabel={[progress.title || "Working…", progress.detail].filter(Boolean).join(". ")}>
          <ActivityIndicator color={colors.accent} size="large" />
          <Text style={styles.title}>{progress.title || "Working…"}</Text>
          {progress.detail != null && <Text style={styles.help}>{progress.detail}</Text>}
          {progress.progress != null && (
            <View style={styles.track}>
              <View style={[styles.fill, { width: `${Math.round(progress.progress * 100)}%` }]} />
            </View>
          )}
        </View>
      ) : (
        <>
          <Text accessibilityRole="header" style={styles.title}>Welcome to Tape</Text>
          <Text style={styles.help}>On a device that has the library, open the library info and choose “Add a device”, then type the code it shows. Both devices must be on the same network.</Text>
          <View style={styles.codeBlocks}>
            {blocks.map((block, index) => (
              <TextInput key={index} ref={(input) => { inputs.current[index] = input; }}
                accessibilityLabel={`Library code, block ${index + 1} of 3`}
                placeholder="XXXX" placeholderTextColor={colors.muted}
                autoCapitalize="characters" autoCorrect={false} spellCheck={false}
                value={block} onChangeText={(text) => updateBlock(index, text)}
                onKeyPress={({ nativeEvent }) => {
                  if (nativeEvent.key !== "Backspace" || block || index === 0) return;
                  const previous = index - 1;
                  const shortened = blocks[previous].slice(0, -1);
                  updateBlock(previous, shortened);
                  inputs.current[previous]?.focus();
                  inputs.current[previous]?.setSelection?.(shortened.length, shortened.length);
                }}
                returnKeyType={index === 2 ? "go" : "next"} submitBehavior="submit"
                onSubmitEditing={() => { if (index < 2) inputs.current[index + 1]?.focus(); else join(); }}
                style={[styles.input, { width: codeBoxWidth }, wrongCode && styles.inputError]} />
            ))}
          </View>
          <Text style={styles.codeHelp}>It’s Crockford Base32, a human-friendly Base32 encoding that accepts O as 0 and I or L as 1.</Text>
          <Pressable accessibilityRole="button" accessibilityLabel="Join library" onPress={join} disabled={!codeComplete}
            accessibilityState={{ disabled: !codeComplete }}
            style={[styles.button, !codeComplete && styles.disabled]}>
            <Text style={styles.buttonText}>Join library</Text>
          </Pressable>
        </>
      )}
      {shownNotice && (
        <View style={styles.errorBox} accessibilityRole="alert">
          <View style={styles.errorIcon}>
            <SharedIcon name="circleAlert" size={18} color={colors.error} />
          </View>
          <View style={styles.errorText}>
            <Text style={styles.errorTitle}>{shownNotice.title}</Text>
            <Text style={styles.errorDetail}>{shownNotice.detail}</Text>
          </View>
        </View>
      )}
    </ScrollView>
    </KeyboardAvoidingView>
  );
}
const useStyles = makeStyles((colors) => ({
  screen: { flex: 1, backgroundColor: colors.background },
  content: { flexGrow: 1, justifyContent: "center", gap: 20, padding: 28 },
  title: { color: colors.text, fontSize: 28, fontWeight: "700" },
  help: { color: colors.secondary, fontSize: 16, lineHeight: 24 },
  activity: { alignItems: "center", gap: 16 },
  track: { alignSelf: "stretch", backgroundColor: colors.raised, borderRadius: 4, height: 8, overflow: "hidden" },
  fill: { backgroundColor: colors.accent, height: 8 },
  codeBlocks: { flexDirection: "row", flexWrap: "wrap", gap: 10 },
  input: {
    textAlign: "center",
    color: colors.text,
    borderWidth: CODE_BORDER,
    borderColor: colors.muted,
    borderRadius: 8,
    paddingVertical: 14,
    paddingHorizontal: CODE_PADDING,
    fontFamily: Platform.OS === "web" ? "monospace" : fonts.mono,
    fontSize: CODE_FONT_SIZE,
  },
  codeHelp: { color: colors.secondary, fontSize: 14 },
  inputError: { borderColor: colors.error },
  button: { backgroundColor: colors.accent, padding: 16, borderRadius: 8, alignItems: "center" },
  disabled: { opacity: 0.5 },
  buttonText: { color: colors.onAccent, fontSize: 17, fontWeight: "600" },
  errorBox: {
    flexDirection: "row",
    alignItems: "flex-start",
    gap: 10,
    paddingHorizontal: 14,
    paddingVertical: 12,
    borderRadius: 10,
    borderWidth: 1,
    borderColor: colors.errorBorder,
    backgroundColor: colors.errorTint,
  },
  errorIcon: { marginTop: 2 },
  errorText: { flex: 1, gap: 3 },
  errorTitle: { color: colors.error, fontSize: 15, fontWeight: "600" },
  errorDetail: { color: colors.secondary, fontSize: 14, lineHeight: 20 },
}));
