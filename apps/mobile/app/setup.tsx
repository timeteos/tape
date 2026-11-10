import { type ComponentRef, useCallback, useEffect, useRef, useState } from "react";
import { ActivityIndicator, KeyboardAvoidingView, Platform, Pressable, ScrollView, StyleSheet, Text, TextInput, View } from "react-native";
import { useRouter } from "expo-router";
import { tapeMobileClient } from "@/src/tape/client";

export default function SetupScreen() {
  const router = useRouter();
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
    if (!codeComplete || joining) return;
    setError(null); setJoining(true);
    try { await tapeMobileClient.joinLibrary(code.trim()); }
    catch (cause) {
      setError(cause instanceof Error ? cause.message : String(cause));
      setJoining(false);
    }
  };

  return (
    <KeyboardAvoidingView style={styles.screen} behavior={Platform.OS === "ios" ? "padding" : "height"}>
    <ScrollView contentContainerStyle={styles.content} keyboardShouldPersistTaps="handled">
      <Text style={styles.title}>Welcome to Tape</Text>
      <Text style={styles.help}>On your desktop, open the library and choose Add a device. Enter the code shown there. Keep both devices on the same Wi-Fi network.</Text>
      <View style={styles.codeBlocks}>
        {blocks.map((block, index) => (
          <TextInput key={index} ref={(input) => { inputs.current[index] = input; }}
            accessibilityLabel={`Library code, block ${index + 1} of 3`}
            placeholder="XXXX" placeholderTextColor="#7E8895"
            autoCapitalize="characters" autoCorrect={false} spellCheck={false}
            value={block} onChangeText={(text) => updateBlock(index, text)}
            onKeyPress={({ nativeEvent }) => {
              if (nativeEvent.key === "Backspace" && !block && index > 0) inputs.current[index - 1]?.focus();
            }}
            returnKeyType={index === 2 ? "go" : "next"} submitBehavior="submit"
            onSubmitEditing={() => { if (index < 2) inputs.current[index + 1]?.focus(); else void join(); }}
            editable={!joining} style={styles.input} />
        ))}
      </View>
      <Pressable accessibilityRole="button" accessibilityLabel="Join library" onPress={join} disabled={joining || !codeComplete}
        style={[styles.button, (joining || !codeComplete) && styles.disabled]}>
        <Text style={styles.buttonText}>{joining ? "Joining…" : "Join library"}</Text>
      </Pressable>
      {joining && <ActivityIndicator color="#F4F7F5" />}
      {error && <Text accessibilityRole="alert" style={styles.error}>{error}</Text>}
    </ScrollView>
    </KeyboardAvoidingView>
  );
}
const styles = StyleSheet.create({
  screen: { flex: 1, backgroundColor: "#101214" },
  content: { flexGrow: 1, justifyContent: "center", gap: 20, padding: 28 },
  title: { color: "#F4F7F5", fontSize: 28, fontWeight: "700" },
  help: { color: "#A8B0BA", fontSize: 16, lineHeight: 24 },
  codeBlocks: { flexDirection: "row", gap: 10 },
  input: { flex: 1, minWidth: 0, textAlign: "center", color: "#F4F7F5", borderWidth: 1, borderColor: "#7E8895", borderRadius: 8, paddingVertical: 14, paddingHorizontal: 4, fontSize: 20 },
  button: { backgroundColor: "#2A6EF5", padding: 16, borderRadius: 8, alignItems: "center" },
  disabled: { opacity: 0.5 },
  buttonText: { color: "#FFF", fontSize: 17, fontWeight: "600" },
  error: { color: "#FF9A9A", fontSize: 16 },
});
