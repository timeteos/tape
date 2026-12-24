import { useEffect, useState } from "react";
import { Alert, Platform, Pressable, Switch, View, type TextStyle, type StyleProp } from "react-native";
import { appVersion, recentLog } from "tape-mobile-bridge";

import { sendReport } from "@/src/tape/bugReport";
import { SheetFrame, SheetTitle } from "./Sheet";
import { Text, TextInput } from "./Text";
import { makeStyles, useColors } from "./theme";

type Problem = { title: string; detail: string };

export function ReportButton({ title, detail }: Problem) {
  const styles = useStyles();
  return (
    <Pressable accessibilityRole="button" onPress={() => showReport?.({ title, detail })} style={styles.link}>
      <Text style={styles.action}>Report a bug</Text>
    </Pressable>
  );
}

export function ErrorMessage({ title, detail, style }: Problem & { style?: StyleProp<TextStyle> }) {
  return (
    <>
      <Text accessibilityRole="alert" style={style}>{detail}</Text>
      <ReportButton title={title} detail={detail} />
    </>
  );
}

// Keep the draft alive even when a retry clears the error that opened it.
let showReport: ((problem: Problem) => void) | undefined;

export function ReportHost() {
  const [problem, setProblem] = useState<Problem | null>(null);
  useEffect(() => {
    showReport = (next) => setProblem((current) => current ?? next);
    return () => { showReport = undefined; };
  }, []);
  return problem && <ReportForm {...problem} close={() => setProblem(null)} />;
}

export function errorAlert(title: string, detail: string, closed?: () => void) {
  Alert.alert(title, detail, [
    { text: "Report a bug", onPress: () => {
      closed?.();
      showReport?.({ title: title === "Tape" ? "Tape error" : title, detail });
    } },
    { text: "OK", onPress: closed },
  ], { cancelable: true, onDismiss: closed });
}

function ReportForm({ title, detail, close }: Problem & { close: () => void }) {
  const styles = useStyles();
  const colors = useColors();
  const [message, setMessage] = useState(detail.slice(0, 20000));
  const [log, setLog] = useState("");
  const [include, setInclude] = useState(false);
  const [preview, setPreview] = useState(false);
  const [sending, setSending] = useState(false);
  const [sent, setSent] = useState(false);
  const [error, setError] = useState("");
  useEffect(() => { void recentLog().then(setLog, () => {}); }, []);
  const [version] = useState(appVersion);
  const os = Platform.OS === "android" ? `${Platform.constants.Model}, Android ${Platform.constants.Release}` : `iOS ${Platform.Version}`;
  async function submit() {
    setSending(true);
    setError("");
    try {
      await sendReport({
        title: title.slice(0, 120), message: message.trim(), platform: Platform.OS,
        app_version: version, os_version: os.slice(0, 128), log: include ? log : undefined,
      });
      setSent(true);
    } catch (failure) {
      setError((failure as Error).message);
    } finally {
      setSending(false);
    }
  }
  const disabled = sending || !message.trim();
  return (
    <SheetFrame aboveModals onClose={() => { if (!sending) close(); }}>
      <SheetTitle>{sent ? "Report sent" : "Report a bug"}</SheetTitle>
      {sent ? <Text style={styles.body}>Thanks for helping improve Tape.</Text> : (
        <>
          <Text style={styles.heading}>{title}</Text>
          <TextInput accessibilityLabel="What happened?" placeholder="What happened?" placeholderTextColor={colors.muted}
            multiline editable={!sending} value={message} maxLength={20000} onChangeText={setMessage} style={styles.input} />
          <Text style={styles.body}>This creates a confidential issue for Tape’s developers. Include what you were doing and remove any private details.</Text>
          <Text style={styles.body}>Tape {version} · {os}</Text>
          {!!log && (
            <>
              <View style={styles.row}>
                <Text style={styles.heading}>Include recent logs</Text>
                <Switch accessibilityLabel="Include recent logs" disabled={sending} value={include} onValueChange={setInclude} />
              </View>
              <Text style={styles.body}>Logs may contain file names, device names and network addresses.</Text>
              <Pressable accessibilityRole="button" onPress={() => setPreview(!preview)} style={styles.link}>
                <Text style={styles.action}>{preview ? "Hide logs" : "Review logs"}</Text>
              </Pressable>
              {preview && <Text selectable style={styles.body}>{log}</Text>}
            </>
          )}
          {!!error && <Text accessibilityRole="alert" style={styles.error}>{error}</Text>}
          <Pressable accessibilityRole="button" disabled={disabled} onPress={submit} style={[styles.send, disabled && { opacity: 0.5 }]}>
            <Text style={styles.label}>{sending ? "Sending…" : "Send report"}</Text>
          </Pressable>
        </>
      )}
      <Pressable accessibilityRole="button" disabled={sending} onPress={close} style={styles.link}>
        <Text style={styles.action}>{sent ? "Done" : "Cancel"}</Text>
      </Pressable>
    </SheetFrame>
  );
}

const useStyles = makeStyles((colors) => ({
  link: { minHeight: 44, alignSelf: "center", justifyContent: "center", paddingHorizontal: 12 },
  action: { color: colors.accent, fontSize: 15, fontWeight: "600" },
  heading: { color: colors.text, fontSize: 15, fontWeight: "600", flexShrink: 1 },
  input: { backgroundColor: colors.raised, color: colors.text, borderRadius: 10, padding: 12, fontSize: 16, minHeight: 108, maxHeight: 200, textAlignVertical: "top", marginVertical: 8 },
  body: { color: colors.secondary, fontSize: 14, lineHeight: 20 },
  row: { flexDirection: "row", alignItems: "center", justifyContent: "space-between", marginTop: 10 },
  send: { backgroundColor: colors.accent, borderRadius: 12, padding: 14, alignItems: "center", marginTop: 8 },
  label: { color: colors.onAccent, fontWeight: "600", fontSize: 16 },
  error: { color: colors.error },
}));
