import { useCallback, useState } from "react";
import { useFocusEffect } from "expo-router";
import { Alert, Pressable, ScrollView, StyleSheet, Switch, Text, View } from "react-native";
import { SafeAreaView } from "react-native-safe-area-context";
import { tapeMobileClient } from "@/src/tape/client";
import type { NotificationSettingsDto } from "@/src/tape/types";

/** Rust's message while `DeleteAllTrackFiles` runs. */
const DELETING = "Deleting downloaded files…";

const DELETE_SCOPE =
  "Deletes the music files of this library from this device, so you can download them again.\n\n" +
  "Kept: the library, its tracks and tags, covers, the files on your other devices and your original files. " +
  "Files another library on this device uses are kept too. If no other device has a deleted file, it cannot be downloaded again.\n\n" +
  "Downloads in progress are cancelled and playback stops.";

export default function NotificationSettings() {
  const [settings, setSettings] = useState<NotificationSettingsDto | null>(null);
  const [downloadMessage, setDownloadMessage] = useState<string | null>(null);
  const [lastError, setLastError] = useState<string | null>(null);
  const [deleteRequested, setDeleteRequested] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useFocusEffect(useCallback(() => {
    let active = true;
    const refresh = async () => {
      try {
        const snapshot = await tapeMobileClient.getSnapshot();
        if (!active) return;
        const app = snapshot.state === "home" ? snapshot.app : null;
        setSettings(app?.notificationSettings ?? null);
        setDownloadMessage(app?.libraryInfo.downloads.message ?? null);
        setLastError(app?.status.lastError ?? null);
      } catch (cause) {
        if (active) setError(cause instanceof Error ? cause.message : String(cause));
      }
    };
    void tapeMobileClient.refreshNotificationPermission().catch(() => {});
    void refresh();
    const timer = setInterval(refresh, 500);
    return () => { active = false; clearInterval(timer); };
  }, []));

  const run = async (action: () => Promise<void>) => {
    setError(null);
    try { await action(); }
    catch (cause) { setError(cause instanceof Error ? cause.message : String(cause)); }
  };

  const deleting = downloadMessage === DELETING;
  const confirmDelete = () => Alert.alert("Delete downloaded music?", DELETE_SCOPE, [
    { text: "Cancel", style: "cancel" },
    {
      text: "Delete files",
      style: "destructive",
      onPress: () => void run(async () => {
        setDeleteRequested(true);
        await tapeMobileClient.deleteDownloadedFiles();
      }),
    },
  ]);

  const permission = settings?.permission;
  const label = permission === "granted" || permission === "notRequired" ? "Notifications allowed"
    : permission === "denied" ? "Notifications are disabled in system settings."
    : permission === "unsupported" ? "Notifications are unavailable."
    : "Allow Tape to notify you about download errors.";

  return (
    <SafeAreaView style={styles.safeArea} edges={["top", "left", "right"]}>
      <ScrollView contentContainerStyle={styles.screen}>
        <Text style={styles.title}>Notifications</Text>
        {!settings ? <Text style={styles.muted}>Open a library to configure notifications.</Text> : <>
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

          <Text style={styles.title}>Storage</Text>
          <Text style={styles.muted}>{"Remove this library's music files from this device to download them again."}</Text>
          <Pressable
            accessibilityRole="button"
            accessibilityLabel="Delete downloaded music"
            accessibilityHint="Asks for confirmation, then deletes this library's music files from this device"
            accessibilityState={{ disabled: deleting, busy: deleting }}
            disabled={deleting}
            onPress={confirmDelete}
            style={({ pressed }) => [styles.dangerButton, (pressed || deleting) && styles.dimmed]}
          >
            <Text style={styles.buttonText}>{deleting ? DELETING : "Delete downloaded music"}</Text>
          </Pressable>
          {deleteRequested && downloadMessage && (
            <Text accessibilityLiveRegion="polite" style={styles.muted}>{downloadMessage}</Text>
          )}
          {deleteRequested && lastError && (
            <Text accessibilityRole="alert" style={styles.error}>{lastError}</Text>
          )}
        </>}
        {error && <Text accessibilityRole="alert" style={styles.error}>{error}</Text>}
      </ScrollView>
    </SafeAreaView>
  );
}
const styles = StyleSheet.create({
  safeArea: { flex: 1, backgroundColor: "#101214" },
  screen: { padding: 24, gap: 20 },
  title: { color: "#F4F7F5", fontSize: 28, fontWeight: "700" },
  muted: { color: "#A8B0BA", fontSize: 16 },
  text: { color: "#F4F7F5", fontSize: 17 },
  row: { flexDirection: "row", alignItems: "center", justifyContent: "space-between" },
  button: { backgroundColor: "#2A6EF5", padding: 16, borderRadius: 8, alignItems: "center" },
  dangerButton: { backgroundColor: "#B42318", padding: 16, borderRadius: 8, alignItems: "center" },
  dimmed: { opacity: 0.6 },
  buttonText: { color: "#FFF", fontSize: 17, fontWeight: "600" },
  error: { color: "#FF9A9A", fontSize: 16 },
});
