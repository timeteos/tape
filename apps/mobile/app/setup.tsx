import { type ComponentRef, useRef, useState } from "react";
import { ActivityIndicator, KeyboardAvoidingView, Platform, Pressable, ScrollView, View } from "react-native";
import { Text, TextInput } from "@/src/components/Text";
import { useSafeAreaInsets } from "react-native-safe-area-context";
import { tapeMobileClient } from "@/src/tape/client";
import type { SetupActivityDto } from "@/src/tape/types";
import { errorMessage, useAppSnapshot } from "@/src/tape/useAppSnapshot";
import { makeStyles, useColors } from "@/src/components/theme";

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
  const [blocks, setBlocks] = useState(["", "", ""]);
  const inputs = useRef<(ComponentRef<typeof TextInput> | null)[]>([]);
  const code = blocks.join("");
  const codeComplete = blocks.every((block) => block.length === 4);

  const updateBlock = (index: number, text: string) => {
    const value = text.toUpperCase().replace(/[^A-Z0-9]/g, "").slice(0, (3 - index) * 4);
    setBlocks((previous) => {
      const next = [...previous];
      next[index] = value.slice(0, 4);
      for (let offset = 4; offset < value.length; offset += 4) {
        next[index + offset / 4] = value.slice(offset, offset + 4);
      }
      return next;
    });
    if (value.length >= 4 && index < 2) {
      inputs.current[Math.min(index + Math.floor(value.length / 4), 2)]?.focus();
    }
  };
  const [error, setError] = useState<string | null>(null);

  // Joining finishes asynchronously in tape-app: the setup activity
  // and the outcome are pushed. The request is over when a state arrives after
  // it with nothing running; an error with it is the failure, none means the
  // library is opening (the root layout then leaves this screen). Never wait
  // in the error state: its commands fail.
  const { state, pushes, error: readError } = useAppSnapshot();
  const inError = state?.state === "error";
  const pushed = state == null ? readError
    : state.state === "setup" ? state.app.status.lastError
    : state.state === "error" ? state.app.lastError : null;
  const activity: SetupActivityDto = state?.state === "setup" ? state.app.activity : { kind: "idle" };
  const idle = activity.kind === "idle";
  const [asked, setAsked] = useState<{ pushes: number; started: boolean } | null>(null);
  const answered = asked != null && pushes > asked.pushes && idle;
  if (asked != null) {
    if (inError || (answered && pushed != null)) setAsked(null);
    else if (!idle && !asked.started) setAsked({ ...asked, started: true });
  }
  const waiting = asked != null && !inError && !(answered && pushed != null);
  const busy = !inError && (!idle || waiting);
  const shownError = error ?? (busy ? null : pushed);

  const request = async (action: () => Promise<void>) => {
    if (busy) return;
    setError(null); setAsked({ pushes, started: false });
    try { await action(); }
    catch (cause) {
      setError(errorMessage(cause));
      setAsked(null);
    }
  };
  const join = () => {
    if (!codeComplete) { setError("Type the code shown on the other device."); return; }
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
                  if (nativeEvent.key === "Backspace" && !block && index > 0) inputs.current[index - 1]?.focus();
                }}
                returnKeyType={index === 2 ? "go" : "next"} submitBehavior="submit"
                onSubmitEditing={() => { if (index < 2) inputs.current[index + 1]?.focus(); else join(); }}
                style={styles.input} />
            ))}
          </View>
          <Pressable accessibilityRole="button" accessibilityLabel="Join library" onPress={join} disabled={!codeComplete}
            accessibilityState={{ disabled: !codeComplete }}
            style={[styles.button, !codeComplete && styles.disabled]}>
            <Text style={styles.buttonText}>Join library</Text>
          </Pressable>
        </>
      )}
      {shownError && <Text accessibilityRole="alert" style={styles.error}>{shownError}</Text>}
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
  codeBlocks: { flexDirection: "row", gap: 10 },
  input: { flex: 1, minWidth: 0, textAlign: "center", color: colors.text, borderWidth: 1, borderColor: colors.muted, borderRadius: 8, paddingVertical: 14, paddingHorizontal: 4, fontSize: 20 },
  button: { backgroundColor: colors.accent, padding: 16, borderRadius: 8, alignItems: "center" },
  disabled: { opacity: 0.5 },
  buttonText: { color: colors.onAccent, fontSize: 17, fontWeight: "600" },
  error: { color: colors.error, fontSize: 16 },
}));
