import { ReportButton } from "@/src/components/BugReport";
import { type ComponentRef, Fragment, useEffect, useRef, useState } from "react";
import { ActivityIndicator, Keyboard, KeyboardAvoidingView, Platform, Pressable, ScrollView, useWindowDimensions, View } from "react-native";
import Animated, { Easing, useAnimatedStyle, useSharedValue, withTiming } from "react-native-reanimated";
import { Text, TextInput } from "@/src/components/Text";
import SharedIcon from "@/src/components/SharedIcon";
import { useSafeAreaInsets } from "react-native-safe-area-context";
import { tapeMobileClient } from "@/src/tape/client";
import type { SetupActivityDto, SetupErrorDto } from "@/src/tape/types";
import { errorMessage, useAppSnapshot } from "@/src/tape/useAppSnapshot";
import { fonts, makeStyles, useColors } from "@/src/components/theme";

const CODE_BLOCK_LENGTH = 4;
const CODE_FONT_SIZE = 20;
const CODE_LETTER_SPACING = 1.5;
const CODE_PADDING = 8;
const CODE_BORDER = 1.5;
const CODE_CARET_SPACE = 4;
// IBM Plex Mono advances by 600 units per 1000-unit em.
const CODE_GLYPH_WIDTH = 0.6;
// Matches iOS's keyboard curve (UIViewAnimationCurve 7).
const KEYBOARD_EASING = Easing.bezier(0.38, 0.7, 0.125, 1);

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
  const { fontScale, height: windowHeight } = useWindowDimensions();
  // KeyboardAvoidingView on iOS animates with LayoutAnimation, which Fabric
  // cancels mid-flight on the focused input and its siblings when onFocus
  // updates React state. Drive iOS bottom padding with Reanimated instead so
  // the whole screen moves in lockstep on both show and hide.
  const keyboardBottom = useSharedValue(0);
  useEffect(() => {
    if (Platform.OS !== "ios") return;
    const animateTo = (target: number, duration: number) => {
      keyboardBottom.set(
        duration > 0 ? withTiming(target, { duration, easing: KEYBOARD_EASING }) : target,
      );
    };
    const show = Keyboard.addListener("keyboardWillShow", (event) => {
      const overlap = event.endCoordinates.screenY > 0
        ? Math.max(0, windowHeight - event.endCoordinates.screenY)
        : 0;
      animateTo(overlap, event.duration ?? 250);
    });
    const hide = Keyboard.addListener("keyboardWillHide", (event) => {
      animateTo(0, event.duration ?? 250);
    });
    return () => {
      show.remove();
      hide.remove();
    };
  }, [keyboardBottom, windowHeight]);
  const iosKeyboardStyle = useAnimatedStyle(() => ({ paddingBottom: keyboardBottom.get() }));
  const codeBoxWidth = Math.ceil(
    CODE_FONT_SIZE * fontScale * CODE_GLYPH_WIDTH * CODE_BLOCK_LENGTH
      + CODE_LETTER_SPACING * CODE_BLOCK_LENGTH,
  ) + 2 * (CODE_PADDING + CODE_BORDER) + CODE_CARET_SPACE;
  const [blocks, setBlocks] = useState(["", "", ""]);
  const [focusedBlock, setFocusedBlock] = useState<number | null>(null);
  const inputs = useRef<(ComponentRef<typeof TextInput> | null)[]>([]);
  // The name of a library to create instead of joining one; `null` while joining.
  const [name, setName] = useState<string | null>(null);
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

  const request = async (failureTitle: string, action: () => Promise<void>) => {
    if (busy) return;
    setError(null); setDismissed(false); setAsked({ pushes, started: false });
    try { await action(); }
    catch (cause) {
      setError({ title: failureTitle, detail: errorMessage(cause), wrongCode: false });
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
    void request("Couldn't join library", () => tapeMobileClient.joinLibrary(code.trim()));
  };
  const showForm = (next: string | null) => {
    setName(next);
    setError(null);
    setDismissed(true);
  };
  const nameReady = name != null && name.trim() !== "";
  const create = () => {
    if (!nameReady) return;
    Keyboard.dismiss();
    void request("Couldn't create the library", () => tapeMobileClient.createLibrary(name.trim()));
  };

  const progress = describe(activity);
  // Nothing running, the request answered without an error: opening.
  if (idle && asked != null && asked.started) progress.title = "Opening your library…";

  const content = (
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
      ) : name != null ? (
        <>
          <View style={styles.header}>
            <Text accessibilityRole="header" style={styles.title}>Create a library</Text>
            <Text style={styles.help}>It starts empty. Music files are imported from a computer, which you can add later.</Text>
          </View>
          <View style={styles.codeField}>
            <Text style={styles.nameLabel}>Library name</Text>
            <TextInput accessibilityLabel="Library name" autoFocus
              selectionColor={colors.accent} returnKeyType="go" submitBehavior="submit"
              value={name} onChangeText={(text) => { setName(text); setError(null); setDismissed(true); }}
              onSubmitEditing={create} style={styles.nameInput} />
          </View>
          <Pressable accessibilityRole="button" accessibilityLabel="Create library" onPress={create} disabled={!nameReady}
            accessibilityState={{ disabled: !nameReady }}
            style={({ pressed }) => [styles.button, !nameReady && styles.disabled, pressed && nameReady && styles.pressed]}>
            <Text style={styles.buttonText}>Create library</Text>
          </Pressable>
          <Pressable accessibilityRole="button" onPress={() => showForm(null)}
            style={({ pressed }) => [styles.secondaryButton, pressed && styles.pressed]}>
            <Text style={styles.secondaryButtonText}>Join a library instead</Text>
          </Pressable>
        </>
      ) : (
        <>
          <View style={styles.header}>
            <Text accessibilityRole="header" style={styles.title}>Welcome to Tape</Text>
            <Text style={styles.help}>
              On a device that already has your library, open{" "}
              <Text style={styles.emphasis}>{"Library\u00A0Info"}</Text> and choose{" "}
              <Text style={styles.emphasis}>{"Add\u00A0a\u00A0device"}</Text>, then type the code here. Both devices must be on the{" "}
              <Text style={styles.emphasis}>{"same\u00A0network"}</Text>.
            </Text>
          </View>
          <View style={styles.codeField}>
            <Text style={styles.codeLabel}>Pairing code</Text>
            <View style={styles.codeBlocks}>
              {blocks.map((block, index) => (
                <Fragment key={index}>
                  <TextInput ref={(input) => { inputs.current[index] = input; }}
                    accessibilityLabel={`Library code, block ${index + 1} of 3`}
                    placeholder="XXXX" placeholderTextColor={colors.faint}
                    selectionColor={colors.accent}
                    autoCapitalize="characters" autoCorrect={false} spellCheck={false}
                    value={block} onChangeText={(text) => updateBlock(index, text)}
                    onFocus={() => setFocusedBlock(index)}
                    onBlur={() => setFocusedBlock((current) => (current === index ? null : current))}
                    onKeyPress={({ nativeEvent }) => {
                      if (nativeEvent.key !== "Backspace" || block || index === 0) return;
                      const previous = index - 1;
                      const shortened = blocks[previous].slice(0, -1);
                      updateBlock(previous, shortened);
                      const target = inputs.current[previous];
                      // Place the cursor once the shortened text has committed:
                      // applied now, the controlled value update moves it again.
                      requestAnimationFrame(() => {
                        target?.focus();
                        target?.setSelection?.(shortened.length, shortened.length);
                      });
                    }}
                    returnKeyType={index === 2 ? "go" : "next"} submitBehavior="submit"
                    onSubmitEditing={() => { if (index < 2) inputs.current[index + 1]?.focus(); else join(); }}
                    style={[
                      styles.input,
                      { width: codeBoxWidth },
                      focusedBlock === index && styles.inputFocused,
                      wrongCode && styles.inputError,
                    ]} />
                  {index < blocks.length - 1 && (
                    <View
                      accessible={false}
                      accessibilityElementsHidden
                      importantForAccessibility="no-hide-descendants"
                      style={styles.separator}
                    />
                  )}
                </Fragment>
              ))}
            </View>
            <Text style={styles.codeHelp}>Crockford Base32 — accepts O as 0, I or L as 1.</Text>
          </View>
          <Pressable accessibilityRole="button" accessibilityLabel="Join library" onPress={join} disabled={!codeComplete}
            accessibilityState={{ disabled: !codeComplete }}
            style={({ pressed }) => [styles.button, !codeComplete && styles.disabled, pressed && codeComplete && styles.pressed]}>
            <Text style={styles.buttonText}>Join library</Text>
          </Pressable>
          <Pressable accessibilityRole="button" onPress={() => showForm("")}
            style={({ pressed }) => [styles.secondaryButton, pressed && styles.pressed]}>
            <Text style={styles.secondaryButtonText}>Create a new library</Text>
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
            <ReportButton title={shownNotice.title} detail={shownNotice.detail} />
          </View>
        </View>
      )}
    </ScrollView>
  );

  if (Platform.OS === "ios") {
    return <Animated.View style={[styles.screen, iosKeyboardStyle]}>{content}</Animated.View>;
  }

  return (
    <KeyboardAvoidingView style={styles.screen} behavior="height">
      {content}
    </KeyboardAvoidingView>
  );
}
const useStyles = makeStyles((colors) => ({
  screen: { flex: 1, backgroundColor: colors.background },
  content: { flexGrow: 1, justifyContent: "center", gap: 24, padding: 28 },
  header: { gap: 10 },
  title: { color: colors.text, fontSize: 28, fontWeight: "700" },
  help: { color: colors.secondary, fontSize: 16, lineHeight: 24 },
  emphasis: { color: colors.text, fontWeight: "700" },
  activity: { alignItems: "center", gap: 16 },
  track: { alignSelf: "stretch", backgroundColor: colors.raised, borderRadius: 4, height: 8, overflow: "hidden" },
  fill: { backgroundColor: colors.accent, height: 8 },
  codeField: { gap: 10 },
  codeLabel: { color: colors.text, fontSize: 14, fontWeight: "600", textAlign: "center" },
  codeBlocks: { flexDirection: "row", flexWrap: "wrap", alignItems: "center", justifyContent: "center", gap: 8 },
  input: {
    textAlign: "center",
    color: colors.text,
    backgroundColor: colors.surface,
    borderWidth: CODE_BORDER,
    borderColor: colors.lineStrong,
    borderRadius: 10,
    paddingVertical: 14,
    paddingHorizontal: CODE_PADDING,
    fontFamily: Platform.OS === "web" ? "monospace" : fonts.mono,
    fontSize: CODE_FONT_SIZE,
    fontWeight: "600",
    letterSpacing: CODE_LETTER_SPACING,
  },
  inputFocused: { borderColor: colors.accent, backgroundColor: colors.raised },
  separator: { width: 8, height: 2, borderRadius: 1, backgroundColor: colors.faint },
  codeHelp: { color: colors.muted, fontSize: 13, lineHeight: 18, textAlign: "center" },
  inputError: { borderColor: colors.error, backgroundColor: colors.errorTint },
  button: { backgroundColor: colors.accent, padding: 16, borderRadius: 10, alignItems: "center" },
  disabled: { opacity: 0.5 },
  pressed: { opacity: 0.8 },
  buttonText: { color: colors.onAccent, fontSize: 17, fontWeight: "600" },
  secondaryButton: { borderColor: colors.lineStrong, borderWidth: 1, padding: 15, borderRadius: 10, alignItems: "center" },
  secondaryButtonText: { color: colors.text, fontSize: 17, fontWeight: "600" },
  nameLabel: { color: colors.text, fontSize: 14, fontWeight: "600" },
  nameInput: {
    color: colors.text,
    backgroundColor: colors.surface,
    borderWidth: CODE_BORDER,
    borderColor: colors.lineStrong,
    borderRadius: 10,
    padding: 14,
    fontSize: 17,
  },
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
