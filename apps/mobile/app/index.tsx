import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  ActivityIndicator,
  Alert,
  FlatList,
  Image,
  KeyboardAvoidingView,
  Platform,
  Pressable,
  StyleSheet,
  Text,
  TextInput,
  View,
} from "react-native";
import { SafeAreaView } from "react-native-safe-area-context";

import { tapeMobileClient } from "@/src/tape/client";
import type {
  AppDto,
  ConnectLibraryDto,
  PlayerDto,
  TrackAvailabilityDto,
  TrackRowDto,
} from "@/src/tape/types";

const SNAPSHOT_INTERVAL_MS = 700;
const TRACK_WINDOW_SIZE = 80;

type LoadState = "loading" | "ready";

export default function TapeMobileScreen() {
  const [snapshot, setSnapshot] = useState<AppDto | null>(null);
  const [loadState, setLoadState] = useState<LoadState>("loading");
  const [bridgeError, setBridgeError] = useState<string | null>(null);
  const [pairingCode, setPairingCode] = useState("");
  const [pendingAction, setPendingAction] = useState<string | null>(null);
  const requestedTrackRange = useRef<string | null>(null);

  const refreshSnapshot = useCallback(async () => {
    try {
      const nextSnapshot = await tapeMobileClient.getSnapshot();
      setSnapshot(nextSnapshot);
      setBridgeError(null);
    } catch (error) {
      setBridgeError(errorMessage(error));
    } finally {
      setLoadState("ready");
    }
  }, []);

  useEffect(() => {
    refreshSnapshot();
    const interval = setInterval(refreshSnapshot, SNAPSHOT_INTERVAL_MS);
    return () => clearInterval(interval);
  }, [refreshSnapshot]);

  const data = snapshot?.library.data;
  const isConnected = data != null && data.kind !== "empty" && data.kind !== "error";
  const trackData = data?.kind === "track" ? data : null;
  const player = snapshot?.player ?? null;
  const hasActiveTrackDownload =
    pendingAction?.startsWith("download:") === true ||
    trackData?.rows.some((track) => track.availability === "downloading") === true;

  useEffect(() => {
    if (!isConnected || trackData != null) {
      return;
    }

    tapeMobileClient
      .setLibraryGroupBy("track")
      .then(refreshSnapshot)
      .catch((error) => setBridgeError(errorMessage(error)));
  }, [isConnected, refreshSnapshot, trackData]);

  useEffect(() => {
    if (trackData == null) {
      requestedTrackRange.current = null;
      return;
    }

    const start = Math.max(0, trackData.visibleStart);
    const end = Math.min(trackData.totalCount, Math.max(TRACK_WINDOW_SIZE, trackData.visibleEnd));
    const key = `${start}:${end}`;
    if (requestedTrackRange.current === key) {
      return;
    }

    requestedTrackRange.current = key;
    tapeMobileClient
      .setLibraryTrackVisibleRange(start, end)
      .then(refreshSnapshot)
      .catch((error) => setBridgeError(errorMessage(error)));
  }, [refreshSnapshot, trackData]);

  useEffect(() => {
    if (!hasActiveTrackDownload) {
      return;
    }

    const refreshDownloadState = async () => {
      try {
        await tapeMobileClient.refreshLibrary();
        await refreshSnapshot();
      } catch (error) {
        setBridgeError(errorMessage(error));
      }
    };

    refreshDownloadState();
    const interval = setInterval(refreshDownloadState, SNAPSHOT_INTERVAL_MS);
    return () => clearInterval(interval);
  }, [hasActiveTrackDownload, refreshSnapshot]);

  const runAction = useCallback(
    async (name: string, action: () => Promise<void>) => {
      setPendingAction(name);
      try {
        await action();
        await refreshSnapshot();
      } catch (error) {
        setBridgeError(errorMessage(error));
      } finally {
        setPendingAction(null);
      }
    },
    [refreshSnapshot],
  );

  const startDiscovery = useCallback(() => {
    runAction("discovery", () => tapeMobileClient.startLibraryDiscovery());
  }, [runAction]);

  const submitPairingCode = useCallback(() => {
    const code = pairingCode.trim();
    if (code.length === 0) {
      return;
    }

    runAction("pairing", () => tapeMobileClient.submitPairingCode(code));
  }, [pairingCode, runAction]);

  const downloadTrack = useCallback(
    (trackId: string) => {
      runAction(`download:${trackId}`, async () => {
        await tapeMobileClient.downloadTrackFromMainNode(trackId);
        await tapeMobileClient.refreshLibrary();
      });
    },
    [runAction],
  );

  const confirmDownloadTrack = useCallback(
    (track: TrackRowDto) => {
      Alert.alert(
        "Download track?",
        `"${track.title}" is not downloaded locally. Download it from the main node?`,
        [
          { text: "Cancel", style: "cancel" },
          { text: "Download", onPress: () => downloadTrack(track.id) },
        ],
      );
    },
    [downloadTrack],
  );

  const playTrack = useCallback(
    (track: TrackRowDto) => {
      if (track.availability === "readyLocal") {
        runAction(`play:${track.id}`, () => tapeMobileClient.playTrack(track.id));
        return;
      }

      if (track.availability === "remoteOnly" || track.availability === "missing") {
        confirmDownloadTrack(track);
        return;
      }

      setBridgeError(`"${track.title}" is not available on this device.`);
    },
    [confirmDownloadTrack, runAction],
  );

  const selectTrack = useCallback(
    (trackId: string) => {
      runAction(`select:${trackId}`, () => tapeMobileClient.selectTrack(trackId));
    },
    [runAction],
  );

  const togglePlayback = useCallback(() => {
    runAction("toggle-playback", () => tapeMobileClient.togglePlayback());
  }, [runAction]);

  const requestNextTrackWindow = useCallback(() => {
    if (trackData == null || trackData.visibleEnd >= trackData.totalCount) {
      return;
    }

    const start = trackData.visibleStart;
    const end = Math.min(trackData.totalCount, trackData.visibleEnd + TRACK_WINDOW_SIZE);
    const key = `${start}:${end}`;
    if (requestedTrackRange.current === key) {
      return;
    }

    requestedTrackRange.current = key;
    tapeMobileClient
      .setLibraryTrackVisibleRange(start, end)
      .then(refreshSnapshot)
      .catch((error) => setBridgeError(errorMessage(error)));
  }, [refreshSnapshot, trackData]);

  const libraryTitle = snapshot?.libraryInfo.libraryName?.trim() || "Tape";
  const trackCountLabel = useMemo(() => {
    if (trackData == null) {
      return null;
    }

    if (trackData.totalCount === 1) {
      return "1 track";
    }

    return `${trackData.totalCount} tracks`;
  }, [trackData]);

  if (loadState === "loading" && snapshot == null) {
    return (
      <SafeAreaView style={styles.screen}>
        <View style={styles.centered}>
          <ActivityIndicator color="#F4F7F5" />
        </View>
      </SafeAreaView>
    );
  }

  if (data?.kind === "error") {
    return (
      <SafeAreaView style={styles.screen}>
        <View style={styles.centered}>
          <Text style={styles.errorTitle}>{data.title}</Text>
          <Text style={styles.mutedText}>{data.message}</Text>
          {bridgeError ? <Text style={styles.bridgeError}>{bridgeError}</Text> : null}
        </View>
      </SafeAreaView>
    );
  }

  if (!isConnected) {
    return (
      <KeyboardAvoidingView
        behavior={Platform.select({ ios: "padding", default: undefined })}
        style={styles.screen}
      >
        <SafeAreaView style={styles.screen}>
          <DisconnectedLibrary
            bridgeError={bridgeError}
            connect={snapshot?.replication.connect ?? null}
            pairingCode={pairingCode}
            pendingAction={pendingAction}
            onPairingCodeChange={setPairingCode}
            onStartDiscovery={startDiscovery}
            onSubmitPairingCode={submitPairingCode}
          />
        </SafeAreaView>
      </KeyboardAvoidingView>
    );
  }

  return (
    <SafeAreaView style={styles.screen}>
      <View style={styles.libraryHeader}>
        <View style={styles.headerTitleBlock}>
          <Text style={styles.libraryName}>{libraryTitle}</Text>
          {trackCountLabel ? <Text style={styles.mutedText}>{trackCountLabel}</Text> : null}
        </View>
        {snapshot?.status.lastError ? (
          <Text style={styles.inlineError}>{snapshot.status.lastError}</Text>
        ) : null}
      </View>

      {trackData == null ? (
        <View style={styles.centered}>
          <ActivityIndicator color="#F4F7F5" />
          <Text style={styles.mutedText}>Loading tracks</Text>
        </View>
      ) : (
        <FlatList
          data={trackData.rows}
          keyExtractor={(item) => item.id}
          renderItem={({ item }) => (
            <TrackRow
              pendingAction={pendingAction}
              track={item}
              onDownload={confirmDownloadTrack}
              onPlay={playTrack}
              onSelect={selectTrack}
            />
          )}
          contentContainerStyle={styles.trackListContent}
          ItemSeparatorComponent={TrackSeparator}
          ListEmptyComponent={<EmptyTrackList />}
          onEndReached={requestNextTrackWindow}
          onEndReachedThreshold={0.55}
        />
      )}

      <PlayerBar
        pending={pendingAction === "toggle-playback"}
        player={player}
        onTogglePlayback={togglePlayback}
      />

      {bridgeError ? <Text style={styles.footerError}>{bridgeError}</Text> : null}
    </SafeAreaView>
  );
}

type DisconnectedLibraryProps = {
  bridgeError: string | null;
  connect: ConnectLibraryDto | null;
  pairingCode: string;
  pendingAction: string | null;
  onPairingCodeChange: (code: string) => void;
  onStartDiscovery: () => void;
  onSubmitPairingCode: () => void;
};

function DisconnectedLibrary({
  bridgeError,
  connect,
  pairingCode,
  pendingAction,
  onPairingCodeChange,
  onStartDiscovery,
  onSubmitPairingCode,
}: DisconnectedLibraryProps) {
  const phase = connect?.phase ?? "idle";
  const peer = connect?.peer ?? null;
  const codeLen = connect?.codeLen ?? 6;
  const isBusy =
    pendingAction === "discovery" ||
    pendingAction === "pairing" ||
    phase === "scanning" ||
    phase === "pairing" ||
    phase === "syncing";

  return (
    <View style={styles.disconnected}>
      <Text style={styles.title}>Not connected to any library</Text>
      <PrimaryButton
        disabled={isBusy}
        label={phase === "scanning" ? "Searching" : "Connect to existing library"}
        onPress={onStartDiscovery}
      />

      <ConnectionStatus connect={connect} />

      {peer ? (
        <View style={styles.peerPanel}>
          <Text style={styles.peerName}>{peer.deviceName}</Text>
          <Text style={styles.mutedText}>{peer.address}</Text>
          <View style={styles.pairingRow}>
            <TextInput
              autoCapitalize="characters"
              autoCorrect={false}
              keyboardType="visible-password"
              maxLength={codeLen}
              onChangeText={(value) => onPairingCodeChange(value.toUpperCase())}
              onSubmitEditing={onSubmitPairingCode}
              placeholder="Pairing code"
              placeholderTextColor="#7E8895"
              returnKeyType="done"
              style={styles.pairingInput}
              value={pairingCode}
            />
            <Pressable
              disabled={pairingCode.length === 0 || pendingAction === "pairing"}
              onPress={onSubmitPairingCode}
              style={({ pressed }) => [
                styles.secondaryButton,
                pressed ? styles.pressed : null,
                pairingCode.length === 0 || pendingAction === "pairing" ? styles.disabled : null,
              ]}
            >
              <Text style={styles.secondaryButtonText}>Pair</Text>
            </Pressable>
          </View>
        </View>
      ) : null}

      {bridgeError ? <Text style={styles.bridgeError}>{bridgeError}</Text> : null}
    </View>
  );
}

function ConnectionStatus({ connect }: { connect: ConnectLibraryDto | null }) {
  if (connect == null || connect.phase === "idle") {
    return null;
  }

  const message = connect.message ?? connectionPhaseLabel(connect.phase);

  return (
    <View style={styles.statusLine}>
      {connect.phase === "scanning" || connect.phase === "syncing" ? (
        <ActivityIndicator color="#F4F7F5" size="small" />
      ) : null}
      <Text style={styles.statusText}>{message}</Text>
    </View>
  );
}

function TrackRow({
  pendingAction,
  track,
  onDownload,
  onPlay,
  onSelect,
}: {
  pendingAction: string | null;
  track: TrackRowDto;
  onDownload: (track: TrackRowDto) => void;
  onPlay: (track: TrackRowDto) => void;
  onSelect: (trackId: string) => void;
}) {
  const isDownloading = pendingAction === `download:${track.id}` || track.availability === "downloading";
  const canDownload = track.availability === "remoteOnly" || track.availability === "missing";

  return (
    <Pressable
      onLongPress={() => onSelect(track.id)}
      onPress={() => onPlay(track)}
      style={({ pressed }) => [
        styles.trackRow,
        track.isSelected ? styles.selectedTrackRow : null,
        track.isCurrent ? styles.currentTrackRow : null,
        pressed ? styles.pressed : null,
      ]}
    >
      <Pressable onPress={() => onPlay(track)} style={styles.playButton}>
        <Text style={styles.playButtonText}>{track.isCurrent ? "||" : ">"}</Text>
      </Pressable>
      <View style={styles.trackTextBlock}>
        <Text numberOfLines={1} style={styles.trackTitle}>
          {track.title}
        </Text>
        <Text numberOfLines={1} style={styles.trackSubtitle}>
          {track.artist}
          {track.album ? ` - ${track.album}` : ""}
        </Text>
      </View>
      <View style={styles.trackMeta}>
        <Text style={styles.duration}>{track.durationLabel}</Text>
        <AvailabilityButton
          availability={track.availability}
          disabled={!canDownload || isDownloading}
          loading={isDownloading}
          onPress={() => onDownload(track)}
        />
      </View>
    </Pressable>
  );
}

function AvailabilityButton({
  availability,
  disabled,
  loading,
  onPress,
}: {
  availability: TrackAvailabilityDto;
  disabled: boolean;
  loading: boolean;
  onPress: () => void;
}) {
  if (availability === "readyLocal") {
    return <Text style={styles.availabilityText}>Local</Text>;
  }

  if (loading) {
    return <ActivityIndicator color="#F4F7F5" size="small" />;
  }

  return (
    <Pressable disabled={disabled} onPress={onPress} style={styles.downloadButton}>
      <Text style={styles.downloadButtonText}>Download</Text>
    </Pressable>
  );
}

function PlayerBar({
  pending,
  player,
  onTogglePlayback,
}: {
  pending: boolean;
  player: PlayerDto | null;
  onTogglePlayback: () => void;
}) {
  if (player == null || player.trackId == null) {
    return null;
  }

  const progress = progressRatio(player);
  const subtitle = [player.artist, player.album].filter(Boolean).join(" - ");

  return (
    <View style={styles.playerBar}>
      {player.artworkPath ? (
        <Image source={{ uri: imageUri(player.artworkPath) }} style={styles.artwork} />
      ) : (
        <View style={styles.artworkFallback}>
          <Text style={styles.artworkFallbackText}>T</Text>
        </View>
      )}
      <View style={styles.playerText}>
        <Text numberOfLines={1} style={styles.playerTitle}>
          {player.title}
        </Text>
        <Text numberOfLines={1} style={styles.playerSubtitle}>
          {subtitle}
        </Text>
        <View style={styles.progressTrack}>
          <View style={[styles.progressFill, { width: `${progress * 100}%` }]} />
        </View>
      </View>
      <Pressable disabled={pending} onPress={onTogglePlayback} style={styles.playerButton}>
        <Text style={styles.playerButtonText}>{player.status === "playing" ? "Pause" : "Play"}</Text>
      </Pressable>
    </View>
  );
}

function PrimaryButton({
  disabled,
  label,
  onPress,
}: {
  disabled?: boolean;
  label: string;
  onPress: () => void;
}) {
  return (
    <Pressable
      disabled={disabled}
      onPress={onPress}
      style={({ pressed }) => [
        styles.primaryButton,
        pressed ? styles.pressed : null,
        disabled ? styles.disabled : null,
      ]}
    >
      <Text style={styles.primaryButtonText}>{label}</Text>
    </Pressable>
  );
}

function TrackSeparator() {
  return <View style={styles.trackSeparator} />;
}

function EmptyTrackList() {
  return (
    <View style={styles.emptyTracks}>
      <Text style={styles.mutedText}>No tracks found</Text>
    </View>
  );
}

function connectionPhaseLabel(phase: ConnectLibraryDto["phase"]) {
  switch (phase) {
    case "scanning":
      return "Searching for a Tape library";
    case "peerFound":
      return "Library found";
    case "pairing":
      return "Pairing";
    case "syncing":
      return "Cloning library";
    case "connected":
      return "Connected";
    case "failed":
      return "Connection failed";
    case "idle":
    default:
      return "";
  }
}

function progressRatio(player: PlayerDto) {
  if (player.durationMs == null || player.durationMs <= 0) {
    return 0;
  }

  return Math.max(0, Math.min(1, player.positionMs / player.durationMs));
}

function imageUri(path: string) {
  if (/^[a-z][a-z0-9+.-]*:\/\//i.test(path)) {
    return path;
  }

  return `file://${path}`;
}

function errorMessage(error: unknown) {
  if (error instanceof Error) {
    return error.message;
  }

  return String(error);
}

const styles = StyleSheet.create({
  screen: {
    flex: 1,
    backgroundColor: "#101214",
  },
  centered: {
    flex: 1,
    alignItems: "center",
    justifyContent: "center",
    gap: 14,
    padding: 24,
  },
  disconnected: {
    flex: 1,
    justifyContent: "center",
    gap: 18,
    padding: 24,
  },
  title: {
    color: "#F4F7F5",
    fontSize: 28,
    fontWeight: "700",
    lineHeight: 34,
  },
  libraryHeader: {
    borderBottomColor: "#2C3440",
    borderBottomWidth: 1,
    gap: 8,
    paddingHorizontal: 18,
    paddingVertical: 14,
  },
  headerTitleBlock: {
    gap: 2,
  },
  libraryName: {
    color: "#F4F7F5",
    fontSize: 24,
    fontWeight: "700",
  },
  mutedText: {
    color: "#A8B0BA",
    fontSize: 14,
    lineHeight: 20,
  },
  inlineError: {
    color: "#FF8A9A",
    fontSize: 13,
  },
  bridgeError: {
    color: "#FF8A9A",
    fontSize: 13,
    lineHeight: 18,
  },
  footerError: {
    backgroundColor: "#3A1620",
    color: "#FFD6DD",
    fontSize: 12,
    paddingHorizontal: 16,
    paddingVertical: 8,
  },
  errorTitle: {
    color: "#FFD6DD",
    fontSize: 22,
    fontWeight: "700",
  },
  primaryButton: {
    alignItems: "center",
    backgroundColor: "#38D6B4",
    borderRadius: 8,
    minHeight: 50,
    justifyContent: "center",
    paddingHorizontal: 18,
    paddingVertical: 14,
  },
  primaryButtonText: {
    color: "#061311",
    fontSize: 16,
    fontWeight: "700",
  },
  secondaryButton: {
    alignItems: "center",
    backgroundColor: "#20262D",
    borderColor: "#39424D",
    borderRadius: 8,
    borderWidth: 1,
    minHeight: 46,
    justifyContent: "center",
    paddingHorizontal: 16,
  },
  secondaryButtonText: {
    color: "#F4F7F5",
    fontSize: 15,
    fontWeight: "700",
  },
  disabled: {
    opacity: 0.45,
  },
  pressed: {
    opacity: 0.72,
  },
  statusLine: {
    alignItems: "center",
    flexDirection: "row",
    gap: 10,
    minHeight: 24,
  },
  statusText: {
    color: "#D8DEE6",
    fontSize: 14,
  },
  peerPanel: {
    backgroundColor: "#171B20",
    borderColor: "#2B333C",
    borderRadius: 8,
    borderWidth: 1,
    gap: 12,
    padding: 14,
  },
  peerName: {
    color: "#F4F7F5",
    fontSize: 17,
    fontWeight: "700",
  },
  pairingRow: {
    flexDirection: "row",
    gap: 10,
  },
  pairingInput: {
    backgroundColor: "#101214",
    borderColor: "#39424D",
    borderRadius: 8,
    borderWidth: 1,
    color: "#F4F7F5",
    flex: 1,
    fontSize: 18,
    fontWeight: "700",
    letterSpacing: 1.5,
    minHeight: 46,
    paddingHorizontal: 14,
  },
  trackListContent: {
    paddingBottom: 112,
  },
  trackRow: {
    alignItems: "center",
    backgroundColor: "#101214",
    flexDirection: "row",
    gap: 12,
    minHeight: 68,
    paddingHorizontal: 14,
    paddingVertical: 10,
  },
  selectedTrackRow: {
    backgroundColor: "#182A2A",
  },
  currentTrackRow: {
    backgroundColor: "#1B3330",
  },
  playButton: {
    alignItems: "center",
    backgroundColor: "#202731",
    borderColor: "#2B333C",
    borderRadius: 22,
    borderWidth: 1,
    height: 44,
    justifyContent: "center",
    width: 44,
  },
  playButtonText: {
    color: "#F4F7F5",
    fontSize: 15,
    fontWeight: "800",
  },
  trackTextBlock: {
    flex: 1,
    minWidth: 0,
  },
  trackTitle: {
    color: "#F4F7F5",
    fontSize: 16,
    fontWeight: "700",
    lineHeight: 21,
  },
  trackSubtitle: {
    color: "#A8B0BA",
    fontSize: 13,
    lineHeight: 18,
    marginTop: 2,
  },
  trackMeta: {
    alignItems: "flex-end",
    gap: 6,
    minWidth: 72,
  },
  duration: {
    color: "#7E8895",
    fontSize: 12,
  },
  availabilityText: {
    color: "#7E8895",
    fontSize: 12,
  },
  downloadButton: {
    backgroundColor: "#20262D",
    borderRadius: 7,
    paddingHorizontal: 9,
    paddingVertical: 5,
  },
  downloadButtonText: {
    color: "#F4F7F5",
    fontSize: 12,
    fontWeight: "700",
  },
  trackSeparator: {
    backgroundColor: "#242B33",
    height: StyleSheet.hairlineWidth,
    marginLeft: 70,
  },
  emptyTracks: {
    alignItems: "center",
    padding: 32,
  },
  playerBar: {
    alignItems: "center",
    backgroundColor: "#171B20",
    borderColor: "#2C3440",
    borderTopWidth: 1,
    bottom: 0,
    flexDirection: "row",
    gap: 12,
    left: 0,
    minHeight: 86,
    paddingHorizontal: 14,
    paddingVertical: 12,
    position: "absolute",
    right: 0,
  },
  artwork: {
    backgroundColor: "#20262D",
    borderRadius: 8,
    height: 58,
    width: 58,
  },
  artworkFallback: {
    alignItems: "center",
    backgroundColor: "#20262D",
    borderRadius: 8,
    height: 58,
    justifyContent: "center",
    width: 58,
  },
  artworkFallbackText: {
    color: "#A8B0BA",
    fontSize: 20,
    fontWeight: "800",
  },
  playerText: {
    flex: 1,
    gap: 4,
    minWidth: 0,
  },
  playerTitle: {
    color: "#F4F7F5",
    fontSize: 15,
    fontWeight: "700",
  },
  playerSubtitle: {
    color: "#A8B0BA",
    fontSize: 12,
  },
  progressTrack: {
    backgroundColor: "#2B333C",
    borderRadius: 2,
    height: 4,
    overflow: "hidden",
  },
  progressFill: {
    backgroundColor: "#38D6B4",
    height: 4,
  },
  playerButton: {
    alignItems: "center",
    backgroundColor: "#38D6B4",
    borderRadius: 8,
    justifyContent: "center",
    minHeight: 42,
    paddingHorizontal: 14,
  },
  playerButtonText: {
    color: "#061311",
    fontSize: 14,
    fontWeight: "800",
  },
});
