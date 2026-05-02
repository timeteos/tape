import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import Svg, { Path } from "react-native-svg";
import {
  ActivityIndicator,
  Alert,
  Image,
  KeyboardAvoidingView,
  Modal,
  Platform,
  Pressable,
  ScrollView,
  StyleSheet,
  Text,
  TextInput,
  View,
} from "react-native";
import type { GestureResponderEvent } from "react-native";
import { SafeAreaView } from "react-native-safe-area-context";
import { useEvent } from "expo";

import { TapeMobileBridgeNativeModule } from "tape-mobile-bridge";
import VirtualizedTrackList from "@/src/components/VirtualizedTrackList";
import { tapeMobileClient } from "@/src/tape/client";
import type {
  AlbumDataDto,
  AlbumRowDto,
  AppDto,
  ConnectLibraryDto,
  LibraryDataDto,
  LibraryGroupByDto,
  PlayerDto,
  TagDto,
  TrackDataDto,
  TrackRowDto,
} from "@/src/tape/types";

// Hermes profiling: shake device → "Start/Stop Profiling" in dev menu
// Or use: npx react-native profile-hermes
// The trace file goes to: /data/user/0/<package>/cache/

const SNAPSHOT_INTERVAL_MS = 700;

type LoadState = "loading" | "ready";

export default function TapeMobileScreen() {
  const [snapshot, setSnapshot] = useState<AppDto | null>(null);
  const [loadState, setLoadState] = useState<LoadState>("loading");
  const [bridgeError, setBridgeError] = useState<string | null>(null);
  const [pairingCode, setPairingCode] = useState("");
  const [pendingAction, setPendingAction] = useState<string | null>(null);
  const lastRequestedRange = useRef<{ start: number; end: number } | null>(
    null,
  );

  const refreshSnapshot = useCallback(async () => {
    const t0 = Date.now();
    try {
      const nextSnapshot = await tapeMobileClient.getSnapshot();
      const dt = Date.now() - t0;
      const trackInfo =
        nextSnapshot.library.data?.kind === "track"
          ? ` rows=${nextSnapshot.library.data.rows.length} window=${nextSnapshot.library.data.visibleStart}-${nextSnapshot.library.data.visibleEnd}`
          : "";
      if (dt > 30) {
        console.log(`[Perf] getSnapshot took ${dt}ms${trackInfo}`);
      }
      setSnapshot(nextSnapshot);
      setBridgeError(null);
    } catch (error) {
      setBridgeError(errorMessage(error));
    } finally {
      setLoadState("ready");
    }
  }, []);

  // Subscribe to native push events — refresh snapshot whenever the Rust backend
  // notifies us that any view model changed. Falls back to polling if events
  // are unavailable (e.g. iOS where the bridge is stubbed).
  const snapshotEvent = useEvent(
    TapeMobileBridgeNativeModule,
    "onSnapshotChanged",
  );
  useEffect(() => {
    refreshSnapshot();
  }, [refreshSnapshot, snapshotEvent]);

  // Fallback polling for platforms without native event support (iOS stub)
  useEffect(() => {
    if (Platform.OS !== "ios") return;
    const interval = setInterval(refreshSnapshot, SNAPSHOT_INTERVAL_MS);
    return () => clearInterval(interval);
  }, [refreshSnapshot]);

  const data = snapshot?.library.data;
  const isConnected =
    data != null && data.kind !== "empty" && data.kind !== "error";
  const trackData = data?.kind === "track" ? data : null;
  const player = snapshot?.player ?? null;
  const albumData = data?.kind === "album" ? data : null;
  const tags = snapshot?.tags ?? { tags: [], hasActiveFilter: false };
  const [tagsVisible, setTagsVisible] = useState(false);
  const [viewSelectorVisible, setViewSelectorVisible] = useState(false);
  const currentGroupBy = useMemo<LibraryGroupByDto>(() => {
    const selected = snapshot?.library.header.groups.find(
      (group) => group.selected,
    )?.kind;
    if (selected === "album") {
      return "album";
    }
    return "track";
  }, [snapshot?.library.header.groups]);
  const hasActiveTrackDownload =
    pendingAction?.startsWith("download:") === true ||
    trackData?.rows.some((track) => track.availability === "downloading") ===
      true;

  // When track data first loads, request the full range if it fits in the buffer.
  // This eliminates placeholders entirely for small-to-medium libraries.
  useEffect(() => {
    if (trackData == null) return;
    if (
      trackData.totalCount <= 1024 &&
      trackData.visibleEnd < trackData.totalCount
    ) {
      tapeMobileClient
        .setLibraryTrackVisibleRange(0, trackData.totalCount)
        .catch((error) => setBridgeError(errorMessage(error)));
      lastRequestedRange.current = { start: 0, end: trackData.totalCount };
    }
  }, [trackData]);

  useEffect(() => {
    if (trackData == null) {
      lastRequestedRange.current = null;
    }
  }, [trackData]);

  useEffect(() => {
    if (!hasActiveTrackDownload) {
      return;
    }

    tapeMobileClient
      .refreshLibrary()
      .catch((error) => setBridgeError(errorMessage(error)));
  }, [hasActiveTrackDownload]);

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
        runAction(`play:${track.id}`, () =>
          tapeMobileClient.playTrack(track.id),
        );
        return;
      }

      if (
        track.availability === "remoteOnly" ||
        track.availability === "missing"
      ) {
        confirmDownloadTrack(track);
        return;
      }

      setBridgeError(`"${track.title}" is not available on this device.`);
    },
    [confirmDownloadTrack, runAction],
  );

  const selectTrack = useCallback(
    (trackId: string) => {
      runAction(`select:${trackId}`, () =>
        tapeMobileClient.selectTrack(trackId),
      );
    },
    [runAction],
  );

  const togglePlayback = useCallback(() => {
    runAction("toggle-playback", () => tapeMobileClient.togglePlayback());
  }, [runAction]);

  const setLibraryGroupBy = useCallback(
    (groupBy: LibraryGroupByDto) => {
      setViewSelectorVisible(false);
      if (groupBy === currentGroupBy) {
        return;
      }
      runAction(`view:${groupBy}`, () =>
        tapeMobileClient.setLibraryGroupBy(groupBy),
      );
    },
    [currentGroupBy, runAction],
  );

  const setSelectedTags = useCallback(
    (selectedTagIds: string[] | null) => {
      runAction("tags", () => tapeMobileClient.setSelectedTags(selectedTagIds));
    },
    [runAction],
  );

  const playFirstVisibleTrack = useCallback(
    (shuffling: boolean) => {
      const trackId = firstPlayableTrackId(trackData, albumData);
      if (trackId == null) {
        setBridgeError("No visible tracks to play.");
        return;
      }

      runAction(shuffling ? "random" : "play-view", () =>
        tapeMobileClient.activateTrackFromView(trackId, shuffling),
      );
    },
    [albumData, runAction, trackData],
  );

  const handleVisibleRangeChange = useCallback(
    (start: number, end: number) => {
      if (trackData == null) return;

      // Clamp to actual data bounds
      const clampedStart = Math.max(0, start);
      const clampedEnd = Math.min(end, trackData.totalCount);

      // The "start" and "end" here already include overscan (±200).
      // Only fire a new request if we're getting close to the edge of what
      // we already have (either from the last request or the current backend window).
      const margin = 50;

      // Check against what we last requested
      const last = lastRequestedRange.current;
      if (
        last != null &&
        clampedStart >= last.start - margin &&
        clampedEnd <= last.end + margin
      ) {
        return;
      }

      // Check against current backend window
      if (
        clampedStart >= trackData.visibleStart - margin &&
        clampedEnd <= trackData.visibleEnd + margin
      ) {
        return;
      }

      lastRequestedRange.current = { start: clampedStart, end: clampedEnd };
      console.log(
        `[Tape] requesting range ${clampedStart}-${clampedEnd} (window was ${trackData.visibleStart}-${trackData.visibleEnd})`,
      );
      tapeMobileClient
        .setLibraryTrackVisibleRange(clampedStart, clampedEnd)
        .catch((error) => setBridgeError(errorMessage(error)));
    },
    [trackData],
  );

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

  const downloadStatus = currentViewDownloadStatus(data);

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
          {bridgeError ? (
            <Text style={styles.bridgeError}>{bridgeError}</Text>
          ) : null}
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
        <View style={styles.topControlRow}>
          <HeaderButton
            icon="tag"
            label="Tags"
            onPress={() => setTagsVisible(true)}
          />
          <View style={styles.headerSpacer} />
          <HeaderButton
            icon="folder"
            label={currentGroupBy === "album" ? "Albums" : "Titles"}
            onPress={() => setViewSelectorVisible(true)}
          />
          <Pressable
            accessibilityLabel={downloadStatus.label}
            style={styles.downloadDot}
          >
            <IconSave
              size={18}
              color={downloadStatus.complete ? "#4ADE80" : "#7E8895"}
            />
          </Pressable>
        </View>
        <View style={styles.playControlRow}>
          <Pressable
            disabled={pendingAction === "play-view"}
            onPress={() => playFirstVisibleTrack(false)}
            style={({ pressed }) => [
              styles.playButton,
              pressed ? styles.pressed : null,
              pendingAction === "play-view" ? styles.disabled : null,
            ]}
          >
            <IconPlay size={16} color="#F4F7F5" />
            <Text style={styles.playButtonText}>Play</Text>
          </Pressable>
          <Pressable
            disabled={pendingAction === "random"}
            onPress={() => playFirstVisibleTrack(true)}
            style={({ pressed }) => [
              styles.playButton,
              pressed ? styles.pressed : null,
              pendingAction === "random" ? styles.disabled : null,
            ]}
          >
            <IconShuffle size={16} color="#F4F7F5" />
            <Text style={styles.playButtonText}>Random</Text>
          </Pressable>
        </View>
        <View style={styles.headerTitleBlock}>
          <Text numberOfLines={1} style={styles.libraryName}>
            {libraryTitle}
          </Text>
          {trackCountLabel ? (
            <Text style={styles.mutedText}>{trackCountLabel}</Text>
          ) : null}
        </View>
        {snapshot?.status.lastError ? (
          <Text style={styles.inlineError}>{snapshot.status.lastError}</Text>
        ) : null}
      </View>

      {trackData != null ? (
        <VirtualizedTrackList
          trackData={trackData}
          pendingAction={pendingAction}
          onPlay={playTrack}
          onDownload={confirmDownloadTrack}
          onSelect={selectTrack}
          onVisibleRangeChange={handleVisibleRangeChange}
        />
      ) : albumData != null ? (
        <AlbumList albumData={albumData} />
      ) : (
        <View style={styles.centered}>
          <ActivityIndicator color="#F4F7F5" />
          <Text style={styles.mutedText}>Loading library</Text>
        </View>
      )}

      <PlayerBar
        pending={pendingAction === "toggle-playback"}
        player={player}
        onTogglePlayback={togglePlayback}
      />

      {bridgeError ? (
        <Text style={styles.footerError}>{bridgeError}</Text>
      ) : null}

      <TagsMenu
        tags={tags.tags}
        hasActiveFilter={tags.hasActiveFilter}
        visible={tagsVisible}
        onClose={() => setTagsVisible(false)}
        onSetSelectedTags={setSelectedTags}
      />
      <ViewSelectorMenu
        currentGroupBy={currentGroupBy}
        visible={viewSelectorVisible}
        onClose={() => setViewSelectorVisible(false)}
        onSelect={setLibraryGroupBy}
      />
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

function IconTag({ size = 20, color = "#F4F7F5" }) {
  return (
    <Svg width={size} height={size} viewBox="0 0 24 24" fill="none">
      <Path
        d="M2 4a2 2 0 0 1 2-2h5.586a2 2 0 0 1 1.414.586l9.414 9.414a2 2 0 0 1 0 2.828l-5.586 5.586a2 2 0 0 1-2.828 0L2.586 11A2 2 0 0 1 2 9.586V4Z"
        stroke={color}
        strokeWidth={2}
      />
      <Path d="M7 7h.01" stroke={color} strokeWidth={2} strokeLinecap="round" />
    </Svg>
  );
}

function IconFolder({ size = 20, color = "#F4F7F5" }) {
  return (
    <Svg width={size} height={size} viewBox="0 0 24 24" fill="none">
      <Path
        d="M3 6a2 2 0 0 1 2-2h3.93a2 2 0 0 1 1.664.89L12 7h7a2 2 0 0 1 2 2v9a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V6Z"
        stroke={color}
        strokeWidth={2}
      />
    </Svg>
  );
}

function IconSave({ size = 20, color = "#F4F7F5" }) {
  return (
    <Svg width={size} height={size} viewBox="0 0 24 24" fill="none">
      <Path
        d="M19 21H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h11l5 5v11a2 2 0 0 1-2 2Z"
        stroke={color}
        strokeWidth={2}
      />
      <Path d="M17 21v-8H7v8M7 3v5h8" stroke={color} strokeWidth={2} />
    </Svg>
  );
}

function IconPlay({ size = 20, color = "#F4F7F5" }) {
  return (
    <Svg width={size} height={size} viewBox="0 0 24 24" fill="none">
      <Path d="M5 3l14 9-14 9V3Z" fill={color} />
    </Svg>
  );
}

function IconShuffle({ size = 20, color = "#F4F7F5" }) {
  return (
    <Svg width={size} height={size} viewBox="0 0 24 24" fill="none">
      <Path
        d="M16 3h5v5M4 20L21 3M21 16v5h-5M15 15l6 6M4 4l5 5"
        stroke={color}
        strokeWidth={2}
        strokeLinecap="round"
        strokeLinejoin="round"
      />
    </Svg>
  );
}

function HeaderButton({
  disabled,
  icon,
  label,
  onPress,
}: {
  disabled?: boolean;
  icon?: "tag" | "folder";
  label: string;
  onPress: () => void;
}) {
  return (
    <Pressable
      disabled={disabled}
      onPress={onPress}
      style={({ pressed }) => [
        styles.headerButton,
        pressed ? styles.pressed : null,
        disabled ? styles.disabled : null,
      ]}
    >
      {icon === "tag" ? <IconTag size={16} color="#A8B0BA" /> : null}
      {icon === "folder" ? <IconFolder size={16} color="#A8B0BA" /> : null}
      <Text numberOfLines={1} style={styles.headerButtonText}>
        {label}
      </Text>
    </Pressable>
  );
}

function TagsMenu({
  tags,
  hasActiveFilter,
  visible,
  onClose,
  onSetSelectedTags,
}: {
  tags: TagDto[];
  hasActiveFilter: boolean;
  visible: boolean;
  onClose: () => void;
  onSetSelectedTags: (selectedTagIds: string[] | null) => void;
}) {
  const selectedCount = hasActiveFilter
    ? tags.filter((tag) => tag.selected).length
    : 0;

  const setTagFromRow = (tag: TagDto) => {
    const multiselect = selectedCount > 1;
    if (!hasActiveFilter) {
      onSetSelectedTags([tag.id]);
      return;
    }
    if (!multiselect && tag.selected) {
      onSetSelectedTags(null);
      return;
    }
    if (!multiselect && !tag.selected) {
      onSetSelectedTags([tag.id]);
      return;
    }

    const selected = tags
      .filter((candidate) =>
        tag.selected
          ? candidate.selected && candidate.id !== tag.id
          : candidate.selected || candidate.id === tag.id,
      )
      .map((candidate) => candidate.id);
    onSetSelectedTags(selected);
  };

  const toggleTagFromDot = (tag: TagDto) => {
    const selected = tags
      .filter((candidate) =>
        tag.selected
          ? candidate.selected && candidate.id !== tag.id
          : candidate.selected || candidate.id === tag.id,
      )
      .map((candidate) => candidate.id);
    onSetSelectedTags(selected);
  };

  return (
    <Modal animationType="slide" transparent visible={visible}>
      <View style={styles.modalBackdrop}>
        <View style={styles.sheet}>
          <View style={styles.sheetHeader}>
            <Text style={styles.sheetTitle}>Tags</Text>
            <View style={styles.sheetActions}>
              {hasActiveFilter ? (
                <HeaderButton
                  label="Select all"
                  onPress={() => onSetSelectedTags(tags.map((tag) => tag.id))}
                />
              ) : null}
              <HeaderButton
                label="Reset"
                onPress={() => onSetSelectedTags(null)}
              />
              <HeaderButton label="Close" onPress={onClose} />
            </View>
          </View>
          <ScrollView contentContainerStyle={styles.tagsList}>
            {tags.map((tag) => (
              <Pressable
                key={tag.id}
                onPress={() => setTagFromRow(tag)}
                style={({ pressed }) => [
                  styles.tagRow,
                  tag.selected && hasActiveFilter
                    ? styles.tagRowSelected
                    : null,
                  pressed ? styles.pressed : null,
                ]}
              >
                {hasActiveFilter ? (
                  <Pressable
                    onPress={(event: GestureResponderEvent) => {
                      event.stopPropagation();
                      toggleTagFromDot(tag);
                    }}
                    style={[
                      styles.tagDot,
                      tag.selected ? styles.tagDotSelected : styles.tagDotOff,
                    ]}
                  />
                ) : null}
                <Text
                  numberOfLines={1}
                  style={[
                    styles.tagName,
                    hasActiveFilter && !tag.selected
                      ? styles.tagNameMuted
                      : null,
                  ]}
                >
                  {tag.name}
                </Text>
                <Text style={styles.tagCount}>{tag.trackCount}</Text>
              </Pressable>
            ))}
          </ScrollView>
        </View>
      </View>
    </Modal>
  );
}

function ViewSelectorMenu({
  currentGroupBy,
  visible,
  onClose,
  onSelect,
}: {
  currentGroupBy: LibraryGroupByDto;
  visible: boolean;
  onClose: () => void;
  onSelect: (groupBy: LibraryGroupByDto) => void;
}) {
  return (
    <Modal animationType="fade" transparent visible={visible}>
      <Pressable onPress={onClose} style={styles.modalBackdrop}>
        <View style={styles.viewMenu}>
          {(["track", "album"] as const).map((groupBy) => (
            <Pressable
              key={groupBy}
              onPress={() => onSelect(groupBy)}
              style={({ pressed }) => [
                styles.viewMenuRow,
                currentGroupBy === groupBy ? styles.viewMenuRowSelected : null,
                pressed ? styles.pressed : null,
              ]}
            >
              <Text style={styles.viewMenuText}>
                {groupBy === "album" ? "Albums" : "Titles"}
              </Text>
            </Pressable>
          ))}
        </View>
      </Pressable>
    </Modal>
  );
}

function AlbumList({ albumData }: { albumData: AlbumDataDto }) {
  return (
    <ScrollView contentContainerStyle={styles.albumListContent}>
      {albumData.rows.map((album) => (
        <AlbumRow
          key={album.albumId ?? `${album.artistName}:${album.albumTitle}`}
          album={album}
        />
      ))}
    </ScrollView>
  );
}

function AlbumRow({ album }: { album: AlbumRowDto }) {
  return (
    <View style={styles.albumRow}>
      {album.artworkPath ? (
        <Image
          source={{ uri: imageUri(album.artworkPath) }}
          style={styles.albumArtwork}
        />
      ) : (
        <View style={styles.albumArtworkFallback}>
          <Text style={styles.artworkFallbackText}>A</Text>
        </View>
      )}
      <View style={styles.albumTextBlock}>
        <Text numberOfLines={1} style={styles.trackTitle}>
          {album.albumTitle}
        </Text>
        <Text numberOfLines={1} style={styles.trackSubtitle}>
          {album.artistName}
        </Text>
      </View>
      <View style={styles.trackMeta}>
        <Text style={styles.duration}>{album.trackCount} tracks</Text>
        <Text style={styles.availabilityText}>
          {albumDownloadStatusLabel(album.downloadStatus)}
        </Text>
      </View>
    </View>
  );
}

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
        label={
          phase === "scanning" ? "Searching" : "Connect to existing library"
        }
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
                pairingCode.length === 0 || pendingAction === "pairing"
                  ? styles.disabled
                  : null,
              ]}
            >
              <Text style={styles.secondaryButtonText}>Pair</Text>
            </Pressable>
          </View>
        </View>
      ) : null}

      {bridgeError ? (
        <Text style={styles.bridgeError}>{bridgeError}</Text>
      ) : null}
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
        <Image
          source={{ uri: imageUri(player.artworkPath) }}
          style={styles.artwork}
        />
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
          <View
            style={[styles.progressFill, { width: `${progress * 100}%` }]}
          />
        </View>
      </View>
      <Pressable
        disabled={pending}
        onPress={onTogglePlayback}
        style={styles.playerButton}
      >
        <Text style={styles.playerButtonText}>
          {player.status === "playing" ? "Pause" : "Play"}
        </Text>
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

function firstPlayableTrackId(
  trackData: (TrackDataDto & { kind: "track" }) | null,
  albumData: AlbumDataDto | null,
) {
  if (trackData != null) {
    return trackData.rows[0]?.id ?? null;
  }

  return (
    albumData?.rows.find((album) => album.trackIds.length > 0)?.trackIds[0] ??
    null
  );
}

function currentViewDownloadStatus(data: LibraryDataDto | null | undefined) {
  if (data?.kind === "track") {
    const complete =
      data.rows.length > 0 &&
      data.rows.every((track) => track.availability === "readyLocal");
    return {
      complete,
      label: complete
        ? "Visible titles downloaded"
        : "Some visible titles are not downloaded",
    };
  }

  if (data?.kind === "album") {
    const complete =
      data.rows.length > 0 &&
      data.rows.every((album) => album.downloadStatus === "downloaded");
    return {
      complete,
      label: complete ? "Albums downloaded" : "Some albums are not downloaded",
    };
  }

  return { complete: false, label: "Download status unavailable" };
}

function albumDownloadStatusLabel(status: AlbumRowDto["downloadStatus"]) {
  switch (status) {
    case "downloaded":
      return "Downloaded";
    case "downloading":
      return "Downloading";
    case "partial":
      return "Partial";
    case "notDownloaded":
      return "Remote";
    case "empty":
    default:
      return "Empty";
  }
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
  topControlRow: {
    alignItems: "center",
    flexDirection: "row",
    gap: 8,
  },
  playControlRow: {
    flexDirection: "row",
    gap: 10,
  },
  playButton: {
    alignItems: "center",
    backgroundColor: "#20262D",
    borderRadius: 8,
    flex: 1,
    flexDirection: "row",
    gap: 8,
    justifyContent: "center",
    minHeight: 42,
    paddingVertical: 10,
  },
  playButtonText: {
    color: "#F4F7F5",
    fontSize: 14,
    fontWeight: "700",
  },
  downloadDot: {
    alignItems: "center",
    justifyContent: "center",
    paddingHorizontal: 6,
  },
  headerSpacer: {
    flex: 1,
  },
  headerButton: {
    alignItems: "center",
    flexDirection: "row",
    gap: 6,
    justifyContent: "center",
    minHeight: 38,
    paddingHorizontal: 8,
    paddingVertical: 8,
  },
  headerButtonText: {
    color: "#F4F7F5",
    fontSize: 14,
    fontWeight: "700",
  },
  downloadIndicator: {
    color: "#7E8895",
    fontSize: 22,
    lineHeight: 28,
    minWidth: 30,
    textAlign: "right",
  },
  downloadIndicatorComplete: {
    color: "#38D6B4",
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
  albumListContent: {
    paddingBottom: 112,
  },
  albumRow: {
    alignItems: "center",
    backgroundColor: "#101214",
    flexDirection: "row",
    gap: 12,
    minHeight: 74,
    paddingHorizontal: 14,
    paddingVertical: 10,
  },
  albumArtwork: {
    backgroundColor: "#20262D",
    borderRadius: 8,
    height: 52,
    width: 52,
  },
  albumArtworkFallback: {
    alignItems: "center",
    backgroundColor: "#20262D",
    borderRadius: 8,
    height: 52,
    justifyContent: "center",
    width: 52,
  },
  albumTextBlock: {
    flex: 1,
    minWidth: 0,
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
  modalBackdrop: {
    backgroundColor: "rgba(0, 0, 0, 0.52)",
    flex: 1,
    justifyContent: "flex-start",
  },
  sheet: {
    backgroundColor: "#171B20",
    borderColor: "#2C3440",
    borderTopLeftRadius: 0,
    borderTopRightRadius: 0,
    borderTopWidth: 0,
    flex: 1,
    padding: 14,
    paddingTop: 48,
  },
  sheetHeader: {
    gap: 12,
    marginBottom: 12,
  },
  sheetTitle: {
    color: "#F4F7F5",
    fontSize: 20,
    fontWeight: "800",
  },
  sheetActions: {
    flexDirection: "row",
    flexWrap: "wrap",
    gap: 8,
  },
  tagsList: {
    gap: 6,
    paddingBottom: 18,
  },
  tagRow: {
    alignItems: "center",
    backgroundColor: "#101214",
    borderRadius: 8,
    flexDirection: "row",
    gap: 10,
    minHeight: 48,
    paddingHorizontal: 12,
    paddingVertical: 9,
  },
  tagRowSelected: {
    backgroundColor: "#1B3330",
  },
  tagDot: {
    borderRadius: 7,
    height: 14,
    width: 14,
  },
  tagDotSelected: {
    backgroundColor: "#4ADE80",
  },
  tagDotOff: {
    backgroundColor: "#F87171",
    borderColor: "rgba(0, 0, 0, 0.25)",
    borderWidth: 1,
  },
  tagName: {
    color: "#F4F7F5",
    flex: 1,
    fontSize: 15,
    fontWeight: "700",
    minWidth: 0,
  },
  tagNameMuted: {
    color: "#7E8895",
  },
  tagCount: {
    color: "#A8B0BA",
    fontSize: 13,
    minWidth: 30,
    textAlign: "right",
  },
  viewMenu: {
    backgroundColor: "#171B20",
    borderColor: "#39424D",
    borderRadius: 8,
    borderWidth: 1,
    marginTop: 100,
    alignSelf: "center",
    minWidth: 200,
    overflow: "hidden",
  },
  viewMenuRow: {
    minHeight: 48,
    justifyContent: "center",
    paddingHorizontal: 14,
  },
  viewMenuRowSelected: {
    backgroundColor: "#1B3330",
  },
  viewMenuText: {
    color: "#F4F7F5",
    fontSize: 16,
    fontWeight: "700",
  },
});
