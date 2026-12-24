import { ErrorMessage, ReportButton, errorAlert } from "@/src/components/BugReport";
import { CameraView, useCameraPermissions } from "expo-camera";
import * as Haptics from "expo-haptics";
import { Image } from "expo-image";
import { useKeepAwake } from "expo-keep-awake";
import { useLocalSearchParams, useRouter } from "expo-router";
import { useCallback, useEffect, useRef, useState, type ReactNode } from "react";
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
import Svg, { Path } from "react-native-svg";

import { COVER_RADIUS } from "@/src/components/albumGrid";
import { act } from "@/src/components/Downloads";
import Fade from "@/src/components/Fade";
import QrCode from "@/src/components/QrCode";
import ScreenHeader, { HEADER_HEIGHT } from "@/src/components/ScreenHeader";
import SharedIcon, { type SharedIconName } from "@/src/components/SharedIcon";
import { Text, TextInput } from "@/src/components/Text";
import { fonts, makeStyles, useColors } from "@/src/components/theme";
import { tapeMobileClient } from "@/src/tape/client";
import { formatBytes, formatBytesOf, fraction, tracksText } from "@/src/tape/downloads";
import { cancelReceive, endShare, receiveFrom, shareEnded } from "@/src/tape/share";
import { formatShareCode, isShareCodeComplete, shareCodeFromQr } from "@/src/tape/shareCode";
import type { ShareDto, ShareOfferDto } from "@/src/tape/types";
import { currentApp, errorMessage, useApp } from "@/src/tape/useAppSnapshot";

const CONTENT_PADDING = 24;
const MAX_CONTENT_WIDTH = 480;
const QR_SIZE = 168;
/** Between the code being typed and the keyboard. */
const KEYBOARD_GAP = 16;
/** The back button over the picture: what shows, and what takes the tap. */
const BACK_DISC = 32;
const BACK_TARGET = 44;
/** The four corners that frame a code, in a square of 100. */
const FINDER = "M2 18V8a6 6 0 0 1 6-6h10M82 2h10a6 6 0 0 1 6 6v10M98 82v10a6 6 0 0 1-6 6H82M18 98H8a6 6 0 0 1-6-6V82";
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
  const cover = share != null && "offer" in share ? share.offer.cover : null;
  const asking = share == null && !sending;
  // The cover or the camera, at the top of the screen in place of a header.
  const pictured = cover != null || asking;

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
      {pictured ? (
        <BackOver top={Platform.OS === "ios" ? insets.top : 0} onPress={requestLeave} />
      ) : (
        <ScreenHeader title={sending ? "Give to someone" : "Receive music"} onBack={requestLeave} />
      )}
      {/* It places itself in its parent, under the status bar, and the keyboard in the window. */}
      <KeyboardAvoidingView style={styles.body} enabled={Platform.OS === "android"} behavior="height"
        keyboardVerticalOffset={insets.top + KEYBOARD_GAP}>
        <ScrollView
          automaticallyAdjustKeyboardInsets
          keyboardShouldPersistTaps="handled"
          contentContainerStyle={[styles.content, pictured && styles.underPicture, { paddingBottom: CONTENT_PADDING + insets.bottom }]}
        >
          {cover != null ? <Cover path={cover} /> : null}
          {asking ? <ReceiveForm />
            : <Stage share={share ?? { kind: "preparing" }} sending={sending} onLeave={requestLeave} />}
        </ScrollView>
      </KeyboardAvoidingView>
    </View>
  );
}

/** The header's back button, over the picture: a disc keeps it readable on any picture. */
function BackOver({ top, onPress }: { top: number; onPress: () => void }) {
  const styles = useStyles();
  return (
    <Pressable
      accessibilityRole="button"
      accessibilityLabel="Back"
      onPress={onPress}
      style={({ pressed }) => [styles.back, { top: top + (HEADER_HEIGHT - BACK_TARGET) / 2 }, pressed && styles.pressed]}
    >
      <View style={styles.backDisc} />
      <View style={styles.backIcon}>
        <SharedIcon name="chevron" size={18} />
      </View>
    </Pressable>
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
          <Heading offer={share.offer} />
          <View style={styles.invitation}>
            <View style={styles.qr}>
              <QrCode modules={share.qr} maxSize={QR_SIZE} label="QR code to receive this music" />
            </View>
            <Text selectable accessibilityLabel={`Code ${share.code.replace(/-/g, "").split("").join(" ")}`} style={styles.code}>
              {share.code.replace(/-/g, "\n")}
            </Text>
          </View>
          <Text style={styles.note}>On the other device, open Receive music, then scan or enter this code.</Text>
          {share.missing > 0 ? (
            <Text style={[styles.note, styles.warning]}>
              {share.missing === 1 ? "1 track is not on this phone and will not be sent."
                : `${tracksText(share.missing)} are not on this phone and will not be sent.`}
            </Text>
          ) : null}
          {share.limit != null ? <Text accessibilityLiveRegion="polite" style={styles.note}>{share.limit}</Text> : null}
        </>
      );
    case "preview":
      return (
        <>
          <View accessible accessibilityLiveRegion="polite" style={styles.offered}>
            <Text style={styles.from}>{share.sender ? `${share.sender} gives you` : "Someone gives you"}</Text>
            <Heading offer={share.offer} />
          </View>
          <View style={styles.answers}>
            <Button
              primary
              label="Accept"
              busy={accepted}
              onPress={() => {
                setAccepted(true);
                tapeMobileClient.dispatchLibrary({ kind: "shareAccept" }).catch((error) => {
                  setAccepted(false);
                  errorAlert("Tape", errorMessage(error));
                });
              }}
            />
            <Button label="Decline" disabled={accepted} onPress={onLeave} />
          </View>
        </>
      );
    case "transferring": {
      const { bytes } = share.offer;
      const percent = Math.round(fraction(share.done, bytes) * 100);
      return (
        <>
          <Heading offer={share.offer} />
          <View
            accessible
            accessibilityRole="progressbar"
            accessibilityLabel={sending ? "Sending" : "Receiving"}
            accessibilityValue={{ min: 0, max: 100, now: percent }}
            style={styles.track}
          >
            <View style={[styles.fill, { width: `${percent}%` }]} />
          </View>
          <Text style={styles.count}>{formatBytesOf(share.done, bytes)}</Text>
          <Text style={styles.note}>Keep Tape open on both devices.</Text>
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

/** A square across the screen, its top and bottom edges faded. */
function Picture({ children }: { children: ReactNode }) {
  const styles = useStyles();
  const side = Math.min(useWindowDimensions().width, MAX_CONTENT_WIDTH);
  return (
    <View style={[styles.picture, { height: side, width: side }]}>
      {children}
      <View pointerEvents="none" style={[styles.edge, styles.topEdge]}>
        <Fade id="sharePictureTop" clear={1} opaque={0} />
      </View>
      <View pointerEvents="none" style={[styles.edge, styles.bottomEdge]}>
        <Fade id="sharePictureBottom" clear={0} opaque={1} />
      </View>
    </View>
  );
}

function Cover({ path }: { path: string }) {
  return (
    <Picture>
      <Image source={{ uri: `file://${path}` }} transition={120} style={StyleSheet.absoluteFill} />
    </Picture>
  );
}

function Heading({ offer }: { offer: ShareOfferDto }) {
  const styles = useStyles();
  return (
    <View style={styles.heading}>
      <Text numberOfLines={2} style={styles.name}>{offer.title}</Text>
      {offer.subtitle != null ? <Text numberOfLines={1} style={styles.subtitle}>{offer.subtitle}</Text> : null}
      <Text style={styles.size}>{`${tracksText(offer.tracks)} · about ${formatBytes(offer.bytes)}`}</Text>
    </View>
  );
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
      {failed && <ReportButton title={title} detail={detail ?? title} />}
    </>
  );
}

/** The sender's code, scanned or typed: a complete one is asked for at once. The core's first state replaces it. */
function ReceiveForm() {
  const styles = useStyles();
  const colors = useColors();
  const [code, setCode] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [asked, setAsked] = useState(false);
  // The code that could not be asked for (Wi-Fi or Bluetooth stayed off): the
  // camera, still on it, must not ask again by itself.
  const [held, setHeld] = useState<string | null>(null);
  // The camera can give a code twice before `asked` is rendered.
  const asking = useRef(false);
  useEffect(() => cancelReceive, []);

  const receive = (from: string) => {
    if (asking.current) return;
    asking.current = true;
    Keyboard.dismiss();
    setAsked(true);
    setHeld(null);
    setError(null);
    receiveFrom(from).catch((failure) => {
      asking.current = false;
      setAsked(false);
      setHeld(from.replace(/-/g, ""));
      setError(errorMessage(failure));
    });
  };

  return (
    <>
      <Scanner
        paused={asked}
        onScan={(data) => {
          const scanned = shareCodeFromQr(data);
          if (scanned == null) {
            setError("This QR code is not from Tape.");
            return;
          }
          if (scanned === held) return;
          void Haptics.notificationAsync(Haptics.NotificationFeedbackType.Success).catch(() => {});
          receive(scanned);
        }}
      />
      <View style={styles.heading}>
        <Text accessibilityRole="header" style={styles.name}>Receive music</Text>
        <Text style={styles.note}>On the other device, choose Give to someone nearby, then scan its code.</Text>
      </View>
      <View style={styles.field}>
        <Text style={styles.label}>Or type the code</Text>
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
            const typed = formatShareCode(text);
            if (typed === code) return;
            setError(null);
            setHeld(null);
            setCode(typed);
            if (isShareCodeComplete(typed)) receive(typed);
          }}
          onSubmitEditing={() => { if (isShareCodeComplete(code)) receive(code); }}
          style={styles.input}
        />
        {error != null ? <ErrorMessage title="Receive music error" detail={error} style={styles.error} /> : null}
        {held != null ? <Button primary label="Try again" onPress={() => receive(held)} /> : null}
      </View>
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
      <Picture>
        <CameraView
          accessibilityLabel="Camera, looking for a QR code"
          style={StyleSheet.absoluteFill}
          facing="back"
          barcodeScannerSettings={{ barcodeTypes: ["qr"] }}
          onBarcodeScanned={paused ? undefined : ({ data }) => onScan(data)}
          onMountError={({ message }) => setFailure(message)}
        />
        <View pointerEvents="none" style={styles.finder}>
          <Svg width="100%" height="100%" viewBox="0 0 100 100">
            <Path d={FINDER} fill="none" stroke="#FFFFFF" strokeOpacity={0.9} strokeWidth={1.6} strokeLinecap="round" />
          </Svg>
        </View>
      </Picture>
    );
  }
  if (permission == null) return <Picture><View style={styles.cameraOff} /></Picture>;
  const blocked = !permission.granted && !permission.canAskAgain;
  return (
    <Picture>
      <View style={styles.cameraOff}>
        <Text style={styles.help}>
          {failure != null ? "The camera is not available. Type the code instead."
            : blocked ? "Tape may not use the camera. Allow it in the system settings, or type the code."
              : "Tape needs the camera to scan the QR code."}
        </Text>
        {failure != null ? <ReportButton title="Camera unavailable" detail={failure} /> : blocked ? (
          <Button label="Open settings" onPress={() => act(() => Linking.openSettings())} />
        ) : (
          <Button label="Scan QR code" onPress={() => act(request)} />
        )}
      </View>
    </Picture>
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
  // The disc starts where the title and the code do.
  back: {
    alignItems: "center",
    height: BACK_TARGET,
    justifyContent: "center",
    left: CONTENT_PADDING - (BACK_TARGET - BACK_DISC) / 2,
    position: "absolute",
    width: BACK_TARGET,
    zIndex: 1,
  },
  backDisc: { backgroundColor: colors.background, borderRadius: BACK_DISC / 2, height: BACK_DISC, opacity: 0.7, position: "absolute", width: BACK_DISC },
  backIcon: { transform: [{ rotate: "180deg" }] },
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
  underPicture: { justifyContent: "flex-start", paddingTop: 0 },
  picture: { marginHorizontal: -CONTENT_PADDING, overflow: "hidden" },
  edge: { height: 48, left: 0, position: "absolute", right: 0 },
  // A pixel over the picture's edge, which would show through.
  topEdge: { top: -1 },
  bottomEdge: { bottom: -1 },
  heading: { gap: 2 },
  name: { color: colors.text, fontSize: 26, fontWeight: "700", letterSpacing: -0.4 },
  subtitle: { color: colors.secondary, fontSize: 17 },
  size: { color: colors.muted, fontSize: 15 },
  offered: { gap: 4 },
  from: { color: colors.secondary, fontSize: 16 },
  invitation: { alignItems: "center", flexDirection: "row", gap: 24 },
  answers: { gap: 12 },
  note: { color: colors.muted, fontSize: 15, lineHeight: 21 },
  warning: { color: colors.warning },
  title: { color: colors.text, fontSize: 22, fontWeight: "700", textAlign: "center" },
  help: { color: colors.muted, fontSize: 15, lineHeight: 21, textAlign: "center" },
  qr: { borderRadius: COVER_RADIUS, overflow: "hidden" },
  code: { color: colors.text, fontFamily: fonts.mono, fontSize: 28, fontWeight: "600", letterSpacing: 2, lineHeight: 42 },
  track: { backgroundColor: colors.raised, borderRadius: 4, height: 8, overflow: "hidden" },
  fill: { backgroundColor: colors.accent, height: 8 },
  count: { color: colors.secondary, fontFamily: fonts.mono, fontSize: 14 },
  cameraOff: { alignItems: "center", backgroundColor: colors.raised, flex: 1, gap: 14, justifyContent: "center", padding: 48 },
  finder: { height: "64%", left: "18%", position: "absolute", top: "18%", width: "64%" },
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
  error: { color: colors.error, fontSize: 15 },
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
