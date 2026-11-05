import { useCallback, useEffect, useState } from "react";
import { ActivityIndicator, Pressable, ScrollView, StyleSheet, Text, TextInput } from "react-native";
import { useRouter } from "expo-router";
import { tapeMobileClient } from "@/src/tape/client";

export default function SetupScreen() {
  const router = useRouter();
  const [code, setCode] = useState("");
  const [joining, setJoining] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const refresh = useCallback(async () => {
    try {
      const snapshot = await tapeMobileClient.getSnapshot();
      if (snapshot.state === "home") { router.replace("/(tabs)/library"); return; }
      const message = snapshot.state === "setup" ? snapshot.app.status.lastError : snapshot.app.lastError;
      if (message) { setError(message); setJoining(false); }
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : String(cause));
      setJoining(false);
    }
  }, [router]);

  useEffect(() => {
    refresh();
    // Joining finishes asynchronously in tape-app; this also observes errors
    // before a native event subscription is created on the library screen.
    const timer = setInterval(refresh, 700);
    return () => clearInterval(timer);
  }, [refresh]);

  const join = async () => {
    if (!code.trim() || joining) return;
    setError(null); setJoining(true);
    try { await tapeMobileClient.joinLibrary(code.trim()); }
    catch (cause) {
      setError(cause instanceof Error ? cause.message : String(cause));
      setJoining(false);
    }
  };

  return (
    <ScrollView contentContainerStyle={styles.content} keyboardShouldPersistTaps="handled" style={styles.screen}>
      <Text style={styles.title}>Welcome to Tape</Text>
      <Text style={styles.help}>On your desktop, open the library and choose Add a device. Enter the code shown there. Keep both devices on the same Wi-Fi network.</Text>
      <TextInput accessibilityLabel="Library code" placeholder="Code from your desktop" placeholderTextColor="#7E8895"
        autoCapitalize="none" autoCorrect={false} value={code} onChangeText={setCode}
        onSubmitEditing={join} editable={!joining} style={styles.input} />
      <Pressable accessibilityRole="button" accessibilityLabel="Join library" onPress={join} disabled={joining || !code.trim()}
        style={[styles.button, (joining || !code.trim()) && styles.disabled]}>
        <Text style={styles.buttonText}>{joining ? "Joining…" : "Join library"}</Text>
      </Pressable>
      {joining && <ActivityIndicator color="#F4F7F5" />}
      {error && <Text accessibilityRole="alert" style={styles.error}>{error}</Text>}
    </ScrollView>
  );
}
const styles = StyleSheet.create({
  screen: { flex: 1, backgroundColor: "#101214" },
  content: { flexGrow: 1, justifyContent: "center", gap: 20, padding: 28 },
  title: { color: "#F4F7F5", fontSize: 28, fontWeight: "700" },
  help: { color: "#A8B0BA", fontSize: 16, lineHeight: 24 },
  input: { color: "#F4F7F5", borderWidth: 1, borderColor: "#7E8895", borderRadius: 8, padding: 14, fontSize: 18 },
  button: { backgroundColor: "#2A6EF5", padding: 16, borderRadius: 8, alignItems: "center" },
  disabled: { opacity: 0.5 },
  buttonText: { color: "#FFF", fontSize: 17, fontWeight: "600" },
  error: { color: "#FF9A9A", fontSize: 16 },
});
