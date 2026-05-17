import { useCallback, useEffect, useRef, useState } from "react";
import { Pressable, StyleSheet, Text, TextInput, View } from "react-native";
import { useRouter } from "expo-router";

import { tapeMobileClient } from "@/src/tape/client";
import type { ConnectLibraryPhaseDto, SetupDto } from "@/src/tape/types";

export default function SetupScreen() {
  const router = useRouter();
  const [phase, setPhase] = useState<ConnectLibraryPhaseDto | null>(null);
  const [deviceName, setDeviceName] = useState("");
  const [deviceId, setDeviceId] = useState("");
  const [pairingCode, setPairingCode] = useState("");
  const pollingRef = useRef<ReturnType<typeof setInterval> | null>(null);

  const stopPolling = useCallback(() => {
    if (pollingRef.current) {
      clearInterval(pollingRef.current);
      pollingRef.current = null;
    }
  }, []);

  const startPolling = useCallback(() => {
    if (pollingRef.current) return;
    pollingRef.current = setInterval(async () => {
      try {
        const result = await tapeMobileClient.getSnapshot();
        if (result.state === "home") {
          stopPolling();
          router.replace("/(tabs)");
          return;
        }
        if (result.state === "setup") {
          const setup = result.app as SetupDto;
          setPhase(setup.replication.connect.phase);
          if (setup.deviceName) setDeviceName(setup.deviceName);
          if (setup.deviceId) setDeviceId(setup.deviceId);
        }
      } catch {
        // ignore
      }
    }, 700);
  }, [router, stopPolling]);

  useEffect(() => {
    (async () => {
      try {
        const result = await tapeMobileClient.getSnapshot();
        if (result.state === "setup") {
          const setup = result.app as SetupDto;
          if (setup.deviceName) setDeviceName(setup.deviceName);
          if (setup.deviceId) setDeviceId(setup.deviceId);
        }
      } catch {
        // ignore
      }
    })();
    return () => stopPolling();
  }, [stopPolling]);

  const handleConnect = useCallback(async () => {
    await tapeMobileClient.startLibraryDiscovery();
    startPolling();
  }, [startPolling]);

  const handleSubmitCode = useCallback(async () => {
    if (pairingCode.trim()) {
      await tapeMobileClient.submitPairingCode(pairingCode.trim());
    }
  }, [pairingCode]);

  return (
    <View style={styles.container}>
      <View style={styles.content}>
        <Text style={styles.title}>Welcome to Tape</Text>
        <Text style={styles.subtitle}>Connect to a library to get started</Text>

        {deviceName ? (
          <View style={styles.deviceInfo}>
            <Text style={styles.deviceLabel}>This device</Text>
            <Text style={styles.deviceValue}>{deviceName}</Text>
            <Text style={styles.deviceIdText}>{deviceId}</Text>
          </View>
        ) : null}

        <Pressable style={styles.button} onPress={handleConnect}>
          <Text style={styles.buttonText}>Connect Library</Text>
        </Pressable>

        {phase && <Text style={styles.status}>{phase}</Text>}

        {phase === "peerFound" && (
          <View style={styles.pairingRow}>
            <TextInput
              style={styles.pairingInput}
              value={pairingCode}
              onChangeText={setPairingCode}
              placeholder="Pairing code"
              placeholderTextColor="#666"
              autoCapitalize="none"
              autoCorrect={false}
            />
            <Pressable style={styles.button} onPress={handleSubmitCode}>
              <Text style={styles.buttonText}>Submit</Text>
            </Pressable>
          </View>
        )}
      </View>
    </View>
  );
}

const styles = StyleSheet.create({
  container: {
    flex: 1,
    backgroundColor: "#101214",
    alignItems: "center",
    justifyContent: "center",
  },
  content: {
    alignItems: "center",
    gap: 16,
    padding: 32,
  },
  title: {
    color: "#ffffff",
    fontSize: 28,
    fontWeight: "700",
  },
  subtitle: {
    color: "#888",
    fontSize: 16,
  },
  deviceInfo: {
    alignItems: "center",
    gap: 4,
    marginTop: 8,
    paddingVertical: 12,
    paddingHorizontal: 20,
    backgroundColor: "#1a1c1e",
    borderRadius: 10,
  },
  deviceLabel: {
    color: "#666",
    fontSize: 12,
    textTransform: "uppercase",
    letterSpacing: 1,
  },
  deviceValue: {
    color: "#ccc",
    fontSize: 16,
    fontWeight: "600",
  },
  deviceIdText: {
    color: "#555",
    fontSize: 11,
    fontFamily: "monospace",
  },
  button: {
    backgroundColor: "#2a6ef5",
    borderRadius: 8,
    paddingHorizontal: 24,
    paddingVertical: 14,
    marginTop: 16,
  },
  buttonText: {
    color: "#ffffff",
    fontSize: 16,
    fontWeight: "600",
  },
  status: {
    color: "#aaa",
    fontSize: 14,
    marginTop: 8,
  },
  pairingRow: {
    flexDirection: "row",
    gap: 12,
    alignItems: "center",
    marginTop: 12,
  },
  pairingInput: {
    backgroundColor: "#1a1c1e",
    borderColor: "#333",
    borderRadius: 8,
    borderWidth: 1,
    color: "#fff",
    fontSize: 16,
    minHeight: 44,
    paddingHorizontal: 12,
    minWidth: 160,
  },
});
