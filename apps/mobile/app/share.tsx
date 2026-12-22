import { CameraView, useCameraPermissions } from "expo-camera";
import * as Haptics from "expo-haptics";
import { useKeepAwake } from "expo-keep-awake";
import { useLocalSearchParams, useRouter } from "expo-router";
import { useCallback, useEffect, useState, type ReactNode } from "react";
import {
  ActivityIndicator,
  Alert,
  AppState,
  BackHandler,
  Keyboard,
  KeyboardAvoidingView,
  Linking,
  Platform,
  Pressable,
  ScrollView,
  StyleSheet,
  useWindowDimensions,
  View,
} from "react-native";
import { useSafeAreaInsets } from "react-native-safe-area-context";

import { act } from "@/src/components/Downloads";
import QrCode from "@/src/components/QrCode";
import ScreenHeader from "@/src/components/ScreenHeader";
import SharedIcon, { type SharedIconName } from "@/src/components/SharedIcon";
import { Text, TextInput } from "@/src/components/Text";
import { fonts, makeStyles, useColors } from "@/src/components/theme";
import { tapeMobileClient } from "@/src/tape/client";
import { formatBytes, formatBytesOf, fraction, tracksText } from "@/src/tape/downloads";
import { endShare, receiveFrom, shareEnded } from "@/src/tape/share";
import { formatShareCode, isShareCodeComplete, shareCodeFromQr } from "@/src/tape/shareCode";
import type { ShareDto } from "@/src/tape/types";
import { currentApp, errorMessage, useApp } from "@/src/tape/useAppSnapshot";

const CONTENT_PADDING = 24;
const MAX_CONTENT_WIDTH = 480;
const DIRECT_HELP = "Connecting directly over Wi-Fi. Internet access may pause. If an iPhone or iPad asks to join a network, accept.";

/**
 * Music shared with another device (ADR 0019), sent or received. The core
 * runs it and says where it stands; leaving this screen ends it.
 */
export default function ShareScreen() {
  const styles = useStyles();
  const router = useRouter();
  const insets = useSafeAreaInsets();
  const { mode } = useLocalSearchParams<{ mode?: string }>();
  const sending = mode === "send";
  const live = useApp()?.status.share ?? null;
  // What showed as the user left, kept while the screen slides away.
  const [left, setLeft] = useState<{ share: ShareDto | null } | null>(null);
  const share = left != null ? left.share : live;

  const leave = useCallback(() => {
    const current = currentApp()?.status.share ?? null;
    setLeft({ share: current });
    // A form nothing was asked from has nothing to end.
    if (current != null || sending) act(endShare);
    if (router.canGoBack()) router.back();
    else router.replace("/(tabs)");
  }, [router, sending]);

  const requestLeave = useCallback(() => {
    if (left != null) return;
    if (currentApp()?.status.share?.kind !== "transferring") {
      leave();
      return;
    }
    Alert.alert("Stop the transfer?", "The music will not be shared.", [
      { text: "Continue", style: "cancel" },
      { text: "Stop", style: "destructive", onPress: leave },
    ]);
  }, [left, leave]);

  useEffect(() => {
    const subscription = BackHandler.addEventListener("hardwareBackPress", () => {
      requestLeave();
      return true;
    });
    return () => subscription.remove();
  }, [requestLeave]);

  return (
    <View style={[styles.screen, Platform.OS === "ios" && { paddingTop: insets.top }]}>
      {share != null && !shareEnded(share) ? <KeepAwake /> : null}
      <ScreenHeader
        title={sending ? "Share music" : "Receive music"}
        trailing={
          <Pressable
            accessibilityRole="button"
            accessibilityLabel="Close"
            hitSlop={4}
            onPress={requestLeave}
            style={({ pressed }) => [styles.close, pressed && styles.pressed]}
          >
            <SharedIcon name="close" size={20} />
          </Pressable>
        }
      />
      <KeyboardAvoidingView style={styles.body} enabled={Platform.OS === "android"} behavior="height">
        <ScrollView
          automaticallyAdjustKeyboardInsets
          keyboardShouldPersistTaps="handled"
          contentContainerStyle={[styles.content, { paddingBottom: CONTENT_PADDING + insets.bottom }]}
        >
          {share != null || sending ? (
            <Stage share={share ?? { kind: "preparing" }} sending={sending} onLeave={requestLeave} />
          ) : (
            <ReceiveForm />
          )}
        </ScrollView>
      </KeyboardAvoidingView>
    </View>
  );
}

/** Keeps the screen on: asleep, the phone would leave the network. */
function KeepAwake() {
  useKeepAwake();
  return null;
}

/** Where the sharing stands, and what can be done about it. */
function Stage({ share, sending, onLeave }: { share: ShareDto; sending: boolean; onLeave: () => void }) {
  const styles = useStyles();
  const { width } = useWindowDimensions();
  // Answered, until the core moves on.
  const [accepted, setAccepted] = useState(false);

  switch (share.kind) {
    case "preparing":
      return <Waiting title="Preparing the music…" onCancel={onLeave} />;
    case "connecting":
      return <Waiting title="Connecting…" detail={share.direct ? DIRECT_HELP : "Keep Tape open on both devices."} onCancel={onLeave} />;
    case "inviting":
      return (
        <>
          <Text style={styles.lead}>{`${tracksText(share.tracks)} · about ${formatBytes(share.bytes)}`}</Text>
          <View style={styles.qr}>
            <QrCode
              modules={share.qr}
              maxSize={Math.min(width - 2 * CONTENT_PADDING, 320)}
              label="QR code to receive this music"
            />
          </View>
          <Text selectable accessibilityLabel={`Code ${share.code.replace(/-/g, "").split("").join(" ")}`} style={styles.code}>
            {formatShareCode(share.code)}
          </Text>
          <Text style={styles.help}>
            Open Receive music on the other device, then scan or enter this code.
          </Text>
          {share.limit != null ? <Text accessibilityLiveRegion="polite" style={styles.help}>{share.limit}</Text> : null}
          <Button label="Cancel" onPress={onLeave} />
        </>
      );
    case "preview":
      return (
        <>
          <View accessible accessibilityLiveRegion="polite" style={styles.message}>
            <Text style={styles.title}>
              {`Receive ${tracksText(share.tracks)} (about ${formatBytes(share.bytes)}) from ${share.sender}?`}
            </Text>
            <Text style={styles.help}>The music will be copied to this phone and added to your library.</Text>
          </View>
          <Button
            primary
            label="Accept"
            busy={accepted}
            onPress={() => {
              setAccepted(true);
              tapeMobileClient.dispatchLibrary({ kind: "shareAccept" }).catch((error) => {
                setAccepted(false);
                Alert.alert("Tape", errorMessage(error));
              });
            }}
          />
          <Button label="Decline" disabled={accepted} onPress={onLeave} />
        </>
      );
    case "transferring": {
      const percent = Math.round(fraction(share.done, share.bytes) * 100);
      return (
        <>
          <Text accessibilityLiveRegion="polite" style={styles.title}>{sending ? "Sending…" : "Receiving…"}</Text>
          <View
            accessible
            accessibilityRole="progressbar"
            accessibilityLabel="Transfer"
            accessibilityValue={{ min: 0, max: 100, now: percent }}
            style={styles.track}
          >
            <View style={[styles.fill, { width: `${percent}%` }]} />
          </View>
          <Text style={styles.count}>{formatBytesOf(share.done, share.bytes)}</Text>
          <Text style={styles.help}>Keep Tape open on both devices.</Text>
          <Button label="Cancel" onPress={onLeave} />
        </>
      );
    }
    case "sent":
      return <Outcome icon="check" title="Music sent" detail={skippedText(share.skipped)} onDone={onLeave} />;
    case "received":
      return <Outcome icon="check" title="Music received" detail={["It is in your library.", skippedText(share.skipped)].filter(Boolean).join(" ")} onDone={onLeave} />;
    case "declined":
      return <Outcome icon="close" title="Declined" detail={sending ? "The other person declined the music." : undefined} onDone={onLeave} />;
    case "sameLibrary":
      return <Outcome icon="info" title="Same library — no transfer needed" detail="Both devices have this library. Its music syncs between them." onDone={onLeave} />;
    case "failed":
      return (
        <Outcome failed icon="circleAlert" title={sending ? "Couldn't share the music" : "Couldn't receive the music"} detail={share.reason} onDone={onLeave}>
          {sending ? null : (
            // Back to the form.
            <Button primary label="Try again" onPress={() => act(() => tapeMobileClient.dispatchLibrary({ kind: "shareClose" }))} />
          )}
        </Outcome>
      );
  }
}

function skippedText(skipped: number): string | undefined {
  return skipped > 0 ? `${tracksText(skipped)} could not be shared.` : undefined;
}

function Waiting({ title, detail, onCancel }: { title: string; detail?: string; onCancel: () => void }) {
  const styles = useStyles();
  const colors = useColors();
  return (
    <>
      <View accessible accessibilityLiveRegion="polite" accessibilityLabel={[title, detail].filter(Boolean).join(" ")} style={styles.message}>
        <ActivityIndicator size="large" color={colors.accent} />
        <Text style={styles.title}>{title}</Text>
        {detail != null ? <Text style={styles.help}>{detail}</Text> : null}
      </View>
      <Button label="Cancel" onPress={onCancel} />
    </>
  );
}

function Outcome({
  icon,
  title,
  detail,
  failed = false,
  onDone,
  children,
}: {
  icon: SharedIconName;
  title: string;
  detail?: string;
  failed?: boolean;
  onDone: () => void;
  children?: ReactNode;
}) {
  const styles = useStyles();
  const colors = useColors();
  return (
    <>
      <View accessible accessibilityRole={failed ? "alert" : undefined} accessibilityLiveRegion="polite" style={styles.message}>
        <SharedIcon name={icon} size={36} color={failed ? colors.error : colors.accent} />
        <Text style={styles.title}>{title}</Text>
        {detail ? <Text style={styles.help}>{detail}</Text> : null}
      </View>
      {children}
      <Button primary={!failed} label={failed ? "Close" : "Done"} onPress={onDone} />
    </>
  );
}

/** The sender's code, scanned or typed. The core's first state replaces it. */
function ReceiveForm() {
  const styles = useStyles();
  const colors = useColors();
  const [code, setCode] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [asked, setAsked] = useState(false);
  const complete = isShareCodeComplete(code);

  const receive = (from: string) => {
    if (asked) return;
    Keyboard.dismiss();
    setAsked(true);
    setError(null);
    receiveFrom(from).catch((failure) => {
      setAsked(false);
      setError(errorMessage(failure));
    });
  };

  return (
    <>
      <Text style={styles.help}>
        On the other device, share a track, an album, an artist or a tag. Then scan its QR code, or type the code under it.
      </Text>
      <Scanner
        paused={asked}
        onScan={(data) => {
          const scanned = shareCodeFromQr(data);
          if (scanned == null) {
            setError("This QR code is not from Tape.");
            return;
          }
          void Haptics.notificationAsync(Haptics.NotificationFeedbackType.Success).catch(() => {});
          receive(scanned);
        }}
      />
      <View style={styles.field}>
        <Text style={styles.label}>Code</Text>
        <TextInput
          accessibilityLabel="Code shown on the other device"
          placeholder="XXXX-XXXX-XXXX"
          placeholderTextColor={colors.faint}
          selectionColor={colors.accent}
          autoCapitalize="characters"
          autoCorrect={false}
          spellCheck={false}
          autoComplete="off"
          returnKeyType="go"
          submitBehavior="submit"
          editable={!asked}
          value={code}
          onChangeText={(text) => {
            setError(null);
            setCode(formatShareCode(text));
          }}
          onSubmitEditing={() => { if (complete) receive(code); }}
          style={styles.input}
        />
      </View>
      {error != null ? <Text accessibilityRole="alert" style={styles.error}>{error}</Text> : null}
      <Button primary label="Receive" busy={asked} disabled={!complete} onPress={() => receive(code)} />
    </>
  );
}

/** The camera looking for a QR code, or what it needs to: typing the code always works. */
function Scanner({ paused, onScan }: { paused: boolean; onScan: (data: string) => void }) {
  const styles = useStyles();
  const [permission, request, refresh] = useCameraPermissions();
  const [failure, setFailure] = useState<string | null>(null);

  // Back from the system settings, the answer may have changed.
  useEffect(() => {
    const subscription = AppState.addEventListener("change", (next) => {
      if (next === "active") void refresh().catch(() => {});
    });
    return () => subscription.remove();
  }, [refresh]);

  if (permission?.granted && failure == null) {
    return (
      <View style={styles.camera}>
        <CameraView
          accessibilityLabel="Camera, looking for a QR code"
          style={StyleSheet.absoluteFill}
          facing="back"
          barcodeScannerSettings={{ barcodeTypes: ["qr"] }}
          onBarcodeScanned={paused ? undefined : ({ data }) => onScan(data)}
          onMountError={({ message }) => setFailure(message)}
        />
        <View pointerEvents="none" style={styles.finder} />
      </View>
    );
  }
  if (permission == null) return <View style={styles.camera} />;
  const blocked = !permission.granted && !permission.canAskAgain;
  return (
    <View style={[styles.camera, styles.cameraOff]}>
      <Text style={styles.help}>
        {failure != null ? "The camera is not available. Type the code instead."
          : blocked ? "Tape may not use the camera. Allow it in the system settings, or type the code."
            : "Tape needs the camera to scan the QR code."}
      </Text>
      {failure != null ? null : blocked ? (
        <Button label="Open settings" onPress={() => act(() => Linking.openSettings())} />
      ) : (
        <Button label="Scan QR code" onPress={() => act(request)} />
      )}
    </View>
  );
}

function Button({
  label,
  primary = false,
  busy = false,
  disabled = false,
  onPress,
}: {
  label: string;
  primary?: boolean;
  /** Asked already: it waits for the answer. */
  busy?: boolean;
  disabled?: boolean;
  onPress: () => void;
}) {
  const styles = useStyles();
  const colors = useColors();
  const off = disabled || busy;
  return (
    <Pressable
      accessibilityRole="button"
      accessibilityLabel={label}
      accessibilityState={{ disabled: off, busy }}
      disabled={off}
      onPress={onPress}
      style={({ pressed }) => [styles.button, primary && styles.primary, pressed && styles.pressed, disabled && styles.disabled]}
    >
      {busy ? <ActivityIndicator color={primary ? colors.onAccent : colors.text} />
        : <Text style={[styles.buttonText, primary && styles.primaryText]}>{label}</Text>}
    </Pressable>
  );
}

const useStyles = makeStyles((colors) => ({
  screen: { flex: 1, backgroundColor: colors.background },
  close: { alignItems: "center", height: 44, justifyContent: "center", width: 44 },
  body: { flex: 1 },
  content: {
    alignSelf: "center",
    flexGrow: 1,
    gap: 18,
    justifyContent: "center",
    maxWidth: MAX_CONTENT_WIDTH,
    padding: CONTENT_PADDING,
    width: "100%",
  },
  message: { alignItems: "center", gap: 14 },
  lead: { color: colors.secondary, fontSize: 16, textAlign: "center" },
  title: { color: colors.text, fontSize: 22, fontWeight: "700", textAlign: "center" },
  help: { color: colors.muted, fontSize: 15, lineHeight: 21, textAlign: "center" },
  qr: { alignSelf: "center", borderRadius: 12, overflow: "hidden" },
  code: { color: colors.text, fontFamily: fonts.mono, fontSize: 26, fontWeight: "600", letterSpacing: 1.2, textAlign: "center" },
  track: { backgroundColor: colors.raised, borderRadius: 4, height: 8, overflow: "hidden" },
  fill: { backgroundColor: colors.accent, height: 8 },
  count: { color: colors.secondary, fontFamily: fonts.mono, fontSize: 14, textAlign: "center" },
  camera: {
    alignItems: "center",
    alignSelf: "center",
    aspectRatio: 1,
    backgroundColor: colors.raised,
    borderRadius: 14,
    justifyContent: "center",
    maxWidth: 320,
    overflow: "hidden",
    width: "100%",
  },
  cameraOff: { aspectRatio: undefined, gap: 14, padding: 20 },
  finder: { borderColor: "rgba(255, 255, 255, 0.8)", borderRadius: 14, borderWidth: 2, height: "64%", width: "64%" },
  field: { gap: 8 },
  label: { color: colors.text, fontSize: 14, fontWeight: "600" },
  input: {
    backgroundColor: colors.surface,
    borderColor: colors.lineStrong,
    borderRadius: 10,
    borderWidth: 1.5,
    color: colors.text,
    fontFamily: fonts.mono,
    fontSize: 20,
    fontWeight: "600",
    letterSpacing: 1.5,
    paddingHorizontal: 12,
    paddingVertical: 14,
    textAlign: "center",
  },
  error: { color: colors.error, fontSize: 15, textAlign: "center" },
  button: {
    alignItems: "center",
    borderColor: colors.lineStrong,
    borderRadius: 10,
    borderWidth: 1,
    justifyContent: "center",
    minHeight: 48,
    paddingHorizontal: 20,
  },
  primary: { backgroundColor: colors.accent, borderColor: colors.accent },
  buttonText: { color: colors.text, fontSize: 16, fontWeight: "600" },
  primaryText: { color: colors.onAccent },
  pressed: { opacity: 0.6 },
  disabled: { opacity: 0.4 },
}));
