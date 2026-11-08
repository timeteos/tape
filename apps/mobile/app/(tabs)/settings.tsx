import { useCallback, useState } from "react";
import { useFocusEffect } from "expo-router";
import { Pressable, StyleSheet, Switch, Text, View } from "react-native";
import { SafeAreaView } from "react-native-safe-area-context";
import { tapeMobileClient } from "@/src/tape/client";
import type { NotificationSettingsDto } from "@/src/tape/types";

export default function NotificationSettings() {
  const [settings, setSettings] = useState<NotificationSettingsDto | null>(null);
  const [error, setError] = useState<string | null>(null);

  useFocusEffect(useCallback(() => {
    let active = true;
    const refresh = async () => {
      try {
        const snapshot = await tapeMobileClient.getSnapshot();
        if (active) setSettings(snapshot.state === "home" ? snapshot.app.notificationSettings : null);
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

  const permission = settings?.permission;
  const label = permission === "granted" || permission === "notRequired" ? "Notifications allowed"
    : permission === "denied" ? "Notifications are disabled in system settings."
    : permission === "unsupported" ? "Notifications are unavailable."
    : "Allow Tape to notify you about download errors.";

  return (
    <SafeAreaView style={styles.screen} edges={["top", "left", "right"]}>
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
      </>}
      {error && <Text accessibilityRole="alert" style={styles.error}>{error}</Text>}
    </SafeAreaView>
  );
}
const styles = StyleSheet.create({
  screen: { flex: 1, backgroundColor: "#101214", padding: 24, gap: 20 },
  title: { color: "#F4F7F5", fontSize: 28, fontWeight: "700" },
  muted: { color: "#A8B0BA", fontSize: 16 },
  text: { color: "#F4F7F5", fontSize: 17 },
  row: { flexDirection: "row", alignItems: "center", justifyContent: "space-between" },
  button: { backgroundColor: "#2A6EF5", padding: 16, borderRadius: 8, alignItems: "center" },
  buttonText: { color: "#FFF", fontSize: 17, fontWeight: "600" },
  error: { color: "#FF9A9A", fontSize: 16 },
});
