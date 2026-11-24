import { useCallback, useState } from "react";
import { useFocusEffect, useRouter } from "expo-router";
import { Pressable, ScrollView, StyleSheet, Switch, Text, View } from "react-native";
import { useSafeAreaInsets } from "react-native-safe-area-context";
import { colors } from "@/src/components/theme";
import { tapeMobileClient } from "@/src/tape/client";
import { formatBytes } from "@/src/tape/downloads";
import { errorMessage, useApp, useDownloads } from "@/src/tape/useAppSnapshot";

const GB = 1_000_000_000;
/** The free-space margins to choose from, as on desktop with 2 GB added. */
const MARGINS = [1, 2, 5, 10, 20].map((gb) => gb * GB);

export default function Settings() {
  const router = useRouter();
  const insets = useSafeAreaInsets();
  const app = useApp();
  const settings = app?.notificationSettings ?? null;
  const stopped = useDownloads().autoDownloadStopped;
  const [error, setError] = useState<string | null>(null);

  useFocusEffect(useCallback(() => {
    void tapeMobileClient.refreshNotificationPermission().catch(() => {});
  }, []));

  const run = async (action: () => Promise<void>) => {
    setError(null);
    try { await action(); }
    catch (cause) { setError(errorMessage(cause)); }
  };

  const permission = settings?.permission;
  const label = permission === "granted" || permission === "notRequired" ? "Notifications allowed"
    : permission === "denied" ? "Notifications are disabled in system settings."
    : permission === "unsupported" ? "Notifications are unavailable."
    : "Allow Tape to notify you about download errors.";

  return (
    <View style={styles.safeArea}>
      <View style={styles.topBar}>
        <Text accessibilityRole="header" style={styles.heading}>Settings</Text>
        <Pressable
          accessibilityRole="button"
          accessibilityLabel="Close Settings"
          hitSlop={8}
          onPress={() => router.back()}
          style={({ pressed }) => [styles.done, pressed && styles.dimmed]}
        >
          <Text style={styles.doneText}>Done</Text>
        </Pressable>
      </View>
      <ScrollView contentContainerStyle={[styles.screen, { paddingBottom: 24 + insets.bottom }]}>
        {app && (
          <Pressable
            accessibilityRole="button"
            accessibilityLabel={`Library, ${app.libraryInfo.libraryName}`}
            accessibilityHint="Shows the library's devices and lets you leave it"
            onPress={() => router.push("/settings/library-info")}
            style={({ pressed }) => [styles.row, pressed && styles.dimmed]}
          >
            <View style={styles.rowText}>
              <Text style={styles.title}>Library</Text>
              <Text numberOfLines={1} style={styles.muted}>{app.libraryInfo.libraryName}</Text>
            </View>
            <Text style={styles.chevron}>›</Text>
          </Pressable>
        )}
        <Text style={styles.title}>Notifications</Text>
        {!settings || !app ? <Text style={styles.muted}>Open a library to configure notifications.</Text> : <>
          <Text style={styles.muted}>{label}</Text>
          <Pressable accessibilityRole="button" disabled={settings.pending}
            onPress={() => void run(tapeMobileClient.requestNotificationPermission)} style={styles.button}>
            <Text style={styles.buttonText}>{settings.pending ? "Waiting for permission…" : "Allow notifications"}</Text>
          </Pressable>
          <View style={styles.row}>
            <Text style={styles.text}>Download errors</Text>
            <Switch accessibilityLabel="Download error notifications" value={settings.downloadErrors}
              onValueChange={(enabled) => void run(() => tapeMobileClient.setNotificationPreferences(enabled, null))} />
          </View>
          <View style={styles.row}>
            <Text style={styles.text}>Track changes</Text>
            <Switch accessibilityLabel="Track change notifications" value={settings.nowPlaying}
              onValueChange={(enabled) => void run(() => tapeMobileClient.setNotificationPreferences(null, enabled))} />
          </View>

          <Pressable
            accessibilityRole="button"
            accessibilityLabel="Listening"
            accessibilityHint="Shows what you listened to, by week, month or year"
            onPress={() => router.push("/settings/listening")}
            style={({ pressed }) => [styles.row, pressed && styles.dimmed]}
          >
            <View>
              <Text style={styles.title}>Listening</Text>
              <Text style={styles.muted}>Your listening, by period</Text>
            </View>
            <Text style={styles.chevron}>›</Text>
          </Pressable>

          <Pressable
            accessibilityRole="button"
            accessibilityHint="Shows what is on this phone, to remove some of it"
            onPress={() => router.push("/settings/storage")}
            style={({ pressed }) => [styles.row, pressed && styles.dimmed]}
          >
            <View style={styles.rowText}>
              <Text style={styles.title}>Storage</Text>
              <Text style={styles.muted}>
                {`${formatBytes(app.tags.libraryFiles.localBytes)} of music on this phone`}
              </Text>
            </View>
            <Text style={styles.chevron}>›</Text>
          </Pressable>

          <Text style={styles.title}>Downloads</Text>
          <View style={styles.row}>
            <Text style={styles.text}>Whole library</Text>
            <Switch accessibilityLabel="Keep the whole library on this phone" value={app.autoDownloadLibrary}
              onValueChange={(keep) => void run(() => tapeMobileClient.setAutoDownloadLibrary(keep))} />
          </View>
          {!app.autoDownloadLibrary && <>
            <Text style={styles.text}>Keep the tracks of these tags on this phone</Text>
            {app.tags.tags.length === 0 && <Text style={styles.muted}>No tags yet.</Text>}
            {app.tags.tags.map((tag) => (
              <View key={tag.id} style={styles.row}>
                <Text numberOfLines={1} style={styles.tagName}>{tag.name}</Text>
                <Switch accessibilityLabel={`Keep ${tag.name} on this phone`} value={tag.autoDownload}
                  onValueChange={(keep) => void run(() => tapeMobileClient.setAutoDownloadTag(tag.id, keep))} />
              </View>
            ))}
          </>}
          <Text style={styles.text}>Stop before free space falls under</Text>
          <View accessibilityRole="radiogroup" style={styles.choices}>
            {(MARGINS.includes(app.autoDownloadMarginBytes) ? MARGINS : [...MARGINS, app.autoDownloadMarginBytes].sort((a, b) => a - b)).map((bytes) => {
              const chosen = bytes === app.autoDownloadMarginBytes;
              return (
                <Pressable key={bytes} accessibilityRole="radio" accessibilityState={{ checked: chosen }}
                  accessibilityLabel={`Stop before free space falls under ${formatBytes(bytes)}`}
                  onPress={() => void run(() => tapeMobileClient.setAutoDownloadMargin(bytes))}
                  style={({ pressed }) => [styles.choice, chosen && styles.choiceOn, pressed && styles.dimmed]}>
                  <Text style={[styles.choiceText, chosen && styles.choiceTextOn]}>{formatBytes(bytes)}</Text>
                </Pressable>
              );
            })}
          </View>
          {stopped != null && (
            <Text accessibilityRole="alert" style={styles.warning}>
              {`Stopped: ${formatBytes(stopped)} more would leave less than ${formatBytes(app.autoDownloadMarginBytes)} free.`}
            </Text>
          )}
        </>}
        {error && <Text accessibilityRole="alert" style={styles.error}>{error}</Text>}
      </ScrollView>
    </View>
  );
}
const styles = StyleSheet.create({
  safeArea: { flex: 1, backgroundColor: "#101214" },
  topBar: { alignItems: "center", borderBottomColor: "#2C3440", borderBottomWidth: 1, flexDirection: "row", justifyContent: "space-between", minHeight: 56, paddingLeft: 24, paddingRight: 10 },
  heading: { color: "#F4F7F5", fontSize: 17, fontWeight: "700" },
  done: { minHeight: 44, justifyContent: "center", paddingHorizontal: 12 },
  doneText: { color: colors.accent, fontSize: 17, fontWeight: "600" },
  screen: { padding: 24, gap: 20 },
  title: { color: "#F4F7F5", fontSize: 28, fontWeight: "700" },
  muted: { color: "#A8B0BA", fontSize: 16 },
  text: { color: "#F4F7F5", fontSize: 17 },
  row: { flexDirection: "row", alignItems: "center", justifyContent: "space-between" },
  rowText: { flex: 1, minWidth: 0 },
  button: { backgroundColor: "#2A6EF5", padding: 16, borderRadius: 8, alignItems: "center" },
  dimmed: { opacity: 0.6 },
  buttonText: { color: "#FFF", fontSize: 17, fontWeight: "600" },
  chevron: { color: "#A8B0BA", fontSize: 32 },
  error: { color: "#FF9A9A", fontSize: 16 },
  warning: { color: "#E8B35C", fontSize: 16 },
  tagName: { flex: 1, marginRight: 12, fontSize: 17, color: "#F4F7F5" },
  choices: { flexDirection: "row", flexWrap: "wrap", gap: 8 },
  choice: { minHeight: 44, minWidth: 64, paddingHorizontal: 14, borderRadius: 22, backgroundColor: colors.raised, alignItems: "center", justifyContent: "center" },
  choiceOn: { backgroundColor: colors.accentTint, borderWidth: 1, borderColor: colors.accent },
  choiceText: { color: colors.text, fontSize: 15, fontWeight: "600" },
  choiceTextOn: { color: colors.accent },
});
