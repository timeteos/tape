import { useCallback, useState } from "react";
import { useFocusEffect, useRouter } from "expo-router";
import { Pressable, ScrollView, StyleSheet, Switch, Text, View } from "react-native";
import { SafeAreaView } from "react-native-safe-area-context";
import { tapeMobileClient } from "@/src/tape/client";
import { formatBytes } from "@/src/tape/downloads";
import { errorMessage, useApp } from "@/src/tape/useAppSnapshot";

export default function Settings() {
  const router = useRouter();
  const app = useApp();
  const settings = app?.notificationSettings ?? null;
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
    <SafeAreaView style={styles.safeArea} edges={["top", "left", "right"]}>
      <ScrollView contentContainerStyle={styles.screen}>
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
            accessibilityHint="Shows what is on this phone, to remove some of it"
            onPress={() => router.push("/storage")}
            style={({ pressed }) => [styles.row, pressed && styles.dimmed]}
          >
            <View>
              <Text style={styles.title}>Storage</Text>
              <Text style={styles.muted}>
                {`${formatBytes(app.tags.libraryFiles.localBytes)} of music on this phone`}
              </Text>
            </View>
            <Text style={styles.chevron}>›</Text>
          </Pressable>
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
  dimmed: { opacity: 0.6 },
  buttonText: { color: "#FFF", fontSize: 17, fontWeight: "600" },
  chevron: { color: "#A8B0BA", fontSize: 32 },
  error: { color: "#FF9A9A", fontSize: 16 },
});
