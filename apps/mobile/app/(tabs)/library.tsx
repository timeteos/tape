import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useFocusEffect, useRouter } from "expo-router";
import Svg, { Path } from "react-native-svg";
import {
  ActivityIndicator,
  BackHandler,
  Image,
  Modal,
  Pressable,
  ScrollView,
  StyleSheet,
  Text,
  View,
} from "react-native";
import type { GestureResponderEvent } from "react-native";

import CatalogPage, { pageTracks, pageData, type CatalogPageTarget } from "@/src/components/CatalogPage";
import {
  CollectionBadge,
  CollectionButton,
  DownloadsButton,
  FileActions,
  type ActionsTarget,
} from "@/src/components/Downloads";
import VirtualizedTrackList from "@/src/components/VirtualizedTrackList";
import { tapeMobileClient } from "@/src/tape/client";
import { errorMessage, imageUri, useAppSnapshot } from "@/src/tape/useAppSnapshot";
import type {
  AlbumDataDto,
  AlbumRowDto,
  LibraryGroupByDto,
  PlayerDto,
  TagDto,
  TrackRowDto,
} from "@/src/tape/types";

// Hermes profiling: shake device → "Start/Stop Profiling" in dev menu
// Or use: npx react-native profile-hermes
// The trace file goes to: /data/user/0/<package>/cache/

const EMPTY_FILES = { tracks: 0, local: 0, downloading: 0, bytes: 0, localBytes: 0 };

export default function TapeMobileScreen() {
  const router = useRouter();
  const app = useAppSnapshot();
  const snapshot = app.state?.state === "home" ? app.state.app : null;
  const [actionError, setActionError] = useState<string | null>(null);
  const bridgeError = actionError ?? snapshot?.status.lastError ?? app.error;
  const lastRequestedRange = useRef<{ start: number; end: number } | null>(
    null,
  );

  useEffect(() => {
    // While the app opens, the spinner below stays.
    if (app.state != null && app.state.state !== "home" && app.state.state !== "loading") {
      router.replace("/setup");
    }
  }, [app.state, router]);

  const data = snapshot?.library.data;
  const trackData = data?.kind === "track" ? data : null;
  const player = snapshot?.player ?? null;
  const albumData = data?.kind === "album" ? data : null;
  const tags = snapshot?.tags ?? { tags: [], hasActiveFilter: false, libraryFiles: EMPTY_FILES };
  const [tagsVisible, setTagsVisible] = useState(false);
  const [viewSelectorVisible, setViewSelectorVisible] = useState(false);
  const [actions, setActions] = useState<ActionsTarget | null>(null);
  const closeActions = useCallback(() => setActions(null), []);
  const currentGroupBy = useMemo<LibraryGroupByDto>(() => {
    const selected = snapshot?.library.header.groups.find(
      (group) => group.selected,
    )?.kind;
    if (selected === "album") {
      return "album";
    }
    return "track";
  }, [snapshot?.library.header.groups]);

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
        .catch((error) => setActionError(errorMessage(error)));
      lastRequestedRange.current = { start: 0, end: trackData.totalCount };
    }
  }, [trackData]);

  useEffect(() => {
    if (trackData == null) {
      lastRequestedRange.current = null;
    }
  }, [trackData]);

  // The views follow from what Rust pushes: an action only reports failure.
  const runAction = useCallback((action: () => Promise<void>) => {
    setActionError(null);
    action().catch((error) => setActionError(errorMessage(error)));
  }, []);

  // Rows that are not on this phone act on their file instead (never streams).
  const playTrack = useCallback(
    (track: TrackRowDto) => runAction(() => tapeMobileClient.playTrack(track.id)),
    [runAction],
  );

  const showTrackActions = useCallback(
    (track: TrackRowDto) => setActions({ scope: { kind: "track", id: track.id }, name: track.title }),
    [],
  );

  const togglePlayback = useCallback(() => {
    runAction(() => tapeMobileClient.togglePlayback());
  }, [runAction]);

  // --- Album pages: the catalog shows the album, the listing comes back after.
  const [page, setPage] = useState<CatalogPageTarget | null>(null);
  const openAlbum = useCallback(
    (album: AlbumRowDto) => {
      if (album.albumId == null) return;
      setPage({ kind: "album", id: album.albumId, title: album.albumTitle });
      runAction(() => tapeMobileClient.showAlbum(album.albumId!));
    },
    [runAction],
  );
  const closePage = useCallback(() => {
    setPage(null);
    runAction(() => tapeMobileClient.setLibraryGroupBy("album"));
  }, [runAction]);
  const pageOpen = page != null;
  useFocusEffect(
    useCallback(() => {
      if (!pageOpen) return;
      const back = BackHandler.addEventListener("hardwareBackPress", () => {
        closePage();
        return true;
      });
      return () => back.remove();
    }, [closePage, pageOpen]),
  );
  // Another tab may show its own page: this one is closed when left.
  const pageShown = useRef(false);
  useEffect(() => {
    pageShown.current = pageOpen;
  }, [pageOpen]);
  useFocusEffect(
    useCallback(
      () => () => {
        if (pageShown.current) closePage();
      },
      [closePage],
    ),
  );
  const pageView = page == null ? null : pageData(page, data);
  const playAll = useCallback(
    (shuffled: boolean) => {
      const first = pageTracks(pageView).find((track) => track.file === "local");
      if (first != null) runAction(() => tapeMobileClient.activateTrackFromView(first.id, shuffled));
    },
    [pageView, runAction],
  );

  const setLibraryGroupBy = useCallback(
    (groupBy: LibraryGroupByDto) => {
      setViewSelectorVisible(false);
      if (groupBy === currentGroupBy) {
        return;
      }
      runAction(() => tapeMobileClient.setLibraryGroupBy(groupBy));
    },
    [currentGroupBy, runAction],
  );

  const setSelectedTags = useCallback(
    (selectedTagIds: string[] | null) => {
      runAction(() => tapeMobileClient.setSelectedTags(selectedTagIds));
    },
    [runAction],
  );

  const firstPlayable = trackData?.rows.find((track) => track.file === "local")?.id ?? null;
  const playFirstVisibleTrack = useCallback(
    (shuffling: boolean) => {
      if (firstPlayable == null) return;
      runAction(() => tapeMobileClient.activateTrackFromView(firstPlayable, shuffling));
    },
    [firstPlayable, runAction],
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
        .catch((error) => setActionError(errorMessage(error)));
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

  const playerBar = (
    <PlayerBar
      onNext={() => runAction(() => tapeMobileClient.nextTrack())}
      onPrevious={() => runAction(() => tapeMobileClient.previousTrack())}
      player={player}
      onTogglePlayback={togglePlayback}
    />
  );

  if (snapshot == null && app.error) {
    return (
      <View style={styles.screen}>
        <View style={styles.centered}>
          <Text style={styles.errorTitle}>Unable to start Tape</Text>
          <Text accessibilityRole="alert" style={styles.bridgeError}>{app.error}</Text>
          <Pressable accessibilityRole="button" onPress={app.refresh}>
            <Text style={styles.mutedText}>Try again</Text>
          </Pressable>
        </View>
      </View>
    );
  }

  if (snapshot == null) {
    return (
      <View style={styles.screen}>
        <View style={styles.centered}>
          <ActivityIndicator color="#F4F7F5" />
        </View>
      </View>
    );
  }

  if (page != null) {
    return (
      <View style={styles.screen}>
        <CatalogPage
          key={page.id}
          target={page}
          data={data}
          currentTrackId={player?.trackId ?? null}
          isPlaying={player?.status === "playing"}
          error={actionError}
          backLabel="Library"
          onBack={closePage}
          onPlay={playTrack}
          onPlayAll={playAll}
        />
        {playerBar}
      </View>
    );
  }

  if (data?.kind === "error") {
    return (
      <View style={styles.screen}>
        <View style={styles.centered}>
          <Text style={styles.errorTitle}>{data.title}</Text>
          <Text style={styles.mutedText}>{data.message}</Text>
          {bridgeError ? (
            <Text style={styles.bridgeError}>{bridgeError}</Text>
          ) : null}
        </View>
      </View>
    );
  }


  return (
    <View style={styles.screen}>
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
          <DownloadsButton />
        </View>
        <View style={styles.playControlRow}>
          <Pressable
            disabled={firstPlayable == null}
            onPress={() => playFirstVisibleTrack(false)}
            style={({ pressed }) => [
              styles.playButton,
              pressed ? styles.pressed : null,
              firstPlayable == null ? styles.disabled : null,
            ]}
          >
            <IconPlay size={16} color="#F4F7F5" />
            <Text style={styles.playButtonText}>Play</Text>
          </Pressable>
          <Pressable
            disabled={firstPlayable == null}
            onPress={() => playFirstVisibleTrack(true)}
            style={({ pressed }) => [
              styles.playButton,
              pressed ? styles.pressed : null,
              firstPlayable == null ? styles.disabled : null,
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
          {snapshot.downloads.message && <Text style={styles.mutedText}>{snapshot.downloads.message}</Text>}
        </View>
        <CollectionButton scope={{ kind: "library", id: "" }} name="the whole library" files={tags.libraryFiles} />
      </View>

      {trackData != null ? (
        <VirtualizedTrackList
          trackData={trackData}
          currentTrackId={player?.trackId ?? null}
          onPlay={playTrack}
          onLongPress={showTrackActions}
          onVisibleRangeChange={handleVisibleRangeChange}
        />
      ) : albumData != null ? (
        <AlbumList albumData={albumData} onOpen={openAlbum} onLongPress={setActions} />
      ) : (
        <View style={styles.centered}>
          {data?.kind !== "empty" && <ActivityIndicator color="#F4F7F5" />}
          <Text style={styles.mutedText}>{data?.kind === "empty" ? "No tracks yet. Import music on your desktop and let the library sync." : "Loading library"}</Text>
        </View>
      )}

      {playerBar}

      {bridgeError ? (
        <Text style={styles.footerError}>{bridgeError}</Text>
      ) : null}

      <TagsMenu
        tags={tags.tags}
        hasActiveFilter={tags.hasActiveFilter}
        visible={tagsVisible}
        onClose={() => setTagsVisible(false)}
        onSetSelectedTags={setSelectedTags}
        onLongPress={(tag) => setActions({ scope: { kind: "tag", id: tag.id }, name: tag.name })}
      />
      <ViewSelectorMenu
        currentGroupBy={currentGroupBy}
        visible={viewSelectorVisible}
        onClose={() => setViewSelectorVisible(false)}
        onSelect={setLibraryGroupBy}
      />
      <FileActions target={actions} onClose={closeActions} />
    </View>
  );
}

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
  onLongPress,
}: {
  tags: TagDto[];
  hasActiveFilter: boolean;
  visible: boolean;
  onClose: () => void;
  onSetSelectedTags: (selectedTagIds: string[] | null) => void;
  /** The tag's files: download or remove them. */
  onLongPress: (tag: TagDto) => void;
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
                onLongPress={() => onLongPress(tag)}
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
                <CollectionBadge files={tag.files} />
                <Text style={styles.tagCount}>{tag.files.tracks}</Text>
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

function AlbumList({
  albumData,
  onOpen,
  onLongPress,
}: {
  albumData: AlbumDataDto;
  onOpen: (album: AlbumRowDto) => void;
  onLongPress: (target: ActionsTarget) => void;
}) {
  return (
    <ScrollView contentContainerStyle={styles.albumListContent}>
      {albumData.rows.map((album) => (
        <AlbumRow
          key={album.albumId ?? `${album.artistName}:${album.albumTitle}`}
          album={album}
          onOpen={onOpen}
          onLongPress={onLongPress}
        />
      ))}
    </ScrollView>
  );
}

function AlbumRow({
  album,
  onOpen,
  onLongPress,
}: {
  album: AlbumRowDto;
  onOpen: (album: AlbumRowDto) => void;
  onLongPress: (target: ActionsTarget) => void;
}) {
  const albumId = album.albumId;
  return (
    <Pressable
      accessibilityRole="button"
      onPress={() => onOpen(album)}
      onLongPress={
        albumId == null
          ? undefined
          : () => onLongPress({ scope: { kind: "album", id: albumId }, name: album.albumTitle })
      }
      style={({ pressed }) => [styles.albumRow, pressed && styles.pressed]}
    >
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
        <Text style={styles.duration}>{album.files.tracks} tracks</Text>
        <CollectionBadge files={album.files} />
      </View>
    </Pressable>
  );
}

function PlayerBar({
  player,
  onTogglePlayback,
  onNext,
  onPrevious,
}: {
  onNext: () => void;
  onPrevious: () => void;
  player: PlayerDto | null;
  onTogglePlayback: () => void;
}) {
  const [, setTick] = useState(0);
  const moving = player != null && player.positionMoving;
  useEffect(() => {
    if (!moving) {
      return;
    }
    const timer = setInterval(() => setTick((tick) => tick + 1), 500);
    return () => clearInterval(timer);
  }, [moving, player?.trackId]);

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
      <Pressable accessibilityLabel="Previous track" onPress={onPrevious} style={styles.playerButton}>
        <Text style={styles.playerButtonText}>Prev</Text>
      </Pressable>
      <Pressable
        onPress={onTogglePlayback}
        style={styles.playerButton}
      >
        <Text style={styles.playerButtonText}>
          {player.status === "playing" ? "Pause" : "Play"}
        </Text>
      </Pressable>
      <Pressable accessibilityLabel="Next track" onPress={onNext} style={styles.playerButton}>
        <Text style={styles.playerButtonText}>Next</Text>
      </Pressable>
    </View>
  );
}

function positionNow(player: PlayerDto) {
  if (player.positionMoving) {
    return player.positionMs + Math.max(0, Date.now() - player.positionAtMs);
  }
  return player.positionMs;
}

function progressRatio(player: PlayerDto) {
  if (player.durationMs == null || player.durationMs <= 0) {
    return 0;
  }

  return Math.max(0, Math.min(1, positionNow(player) / player.durationMs));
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
    flexDirection: "row",
    gap: 12,
    minHeight: 86,
    paddingHorizontal: 14,
    paddingVertical: 12,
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
