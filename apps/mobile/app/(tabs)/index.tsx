import { useEffect, useState } from "react";
import { StyleSheet, View, Pressable } from "react-native";

import { ThemedText } from "@/components/themed-text";
import { ThemedView } from "@/components/themed-view";
import {
  startDiscovery,
  stopDiscovery,
  addPeerFoundListener,
  addPeerLostListener,
  type DiscoveredPeer,
} from "tape-discovery";

export default function DiscoveryScreen() {
  const [peers, setPeers] = useState<DiscoveredPeer[]>([]);
  const [scanning, setScanning] = useState(false);

  useEffect(() => {
    const foundSub = addPeerFoundListener((peer) => {
      setPeers((prev) => {
        if (prev.some((p) => p.nodeId === peer.nodeId)) return prev;
        return [...prev, peer];
      });
    });

    const lostSub = addPeerLostListener(({ nodeId }) => {
      setPeers((prev) => prev.filter((p) => p.nodeId !== nodeId));
    });

    return () => {
      foundSub.remove();
      lostSub.remove();
      stopDiscovery();
    };
  }, []);

  const toggleScan = () => {
    if (scanning) {
      stopDiscovery();
      setScanning(false);
    } else {
      setPeers([]);
      startDiscovery();
      setScanning(true);
    }
  };

  return (
    <ThemedView style={styles.container}>
      <ThemedText type="title" style={styles.header}>
        Tape
      </ThemedText>
      <ThemedText style={styles.subtitle}>
        Scan the local network for other Tape nodes
      </ThemedText>

      <Pressable style={styles.button} onPress={toggleScan}>
        <ThemedText style={styles.buttonText}>
          {scanning ? "Stop scanning" : "Scan for nodes"}
        </ThemedText>
      </Pressable>

      {scanning && peers.length === 0 && (
        <ThemedText style={styles.searching}>Searching…</ThemedText>
      )}

      {peers.map((peer) => (
        <View key={peer.nodeId} style={styles.peerCard}>
          <ThemedText type="subtitle">{peer.deviceName}</ThemedText>
          <ThemedText style={styles.peerDetail}>
            {peer.address}:{peer.port}
          </ThemedText>
          <ThemedText style={styles.peerDetail}>
            Node: {peer.nodeId.slice(0, 12)}…
          </ThemedText>
        </View>
      ))}
    </ThemedView>
  );
}

const styles = StyleSheet.create({
  container: {
    flex: 1,
    padding: 24,
    paddingTop: 80,
  },
  header: {
    marginBottom: 8,
  },
  subtitle: {
    opacity: 0.6,
    marginBottom: 24,
  },
  button: {
    backgroundColor: "#2563eb",
    paddingVertical: 14,
    paddingHorizontal: 24,
    borderRadius: 12,
    alignItems: "center",
    marginBottom: 24,
  },
  buttonText: {
    color: "#fff",
    fontWeight: "600",
    fontSize: 16,
  },
  searching: {
    opacity: 0.5,
    textAlign: "center",
  },
  peerCard: {
    backgroundColor: "rgba(255,255,255,0.05)",
    borderRadius: 12,
    padding: 16,
    marginBottom: 12,
    borderWidth: 1,
    borderColor: "rgba(255,255,255,0.1)",
  },
  peerDetail: {
    opacity: 0.6,
    fontSize: 13,
    marginTop: 4,
  },
});
