import React from "react";
import {
  ActivityIndicator,
  Image,
  Pressable,
  SectionList,
  StyleSheet,
  Text,
  View,
} from "react-native";
import Svg, { Path } from "react-native-svg";

import { imageUri } from "@/src/tape/useAppSnapshot";
import type {
  AlbumRowDto,
  LibraryDataDto,
  TrackRowDto,
} from "@/src/tape/types";

/** An album or artist page opened from search. */
export type CatalogPageTarget = {
  kind: "album" | "artist";
  id: string;
  title: string;
  /** The track the search result pointed at, shown highlighted. */
  highlightTrackId?: string;
};

type Section = { album: AlbumRowDto | null; data: TrackRowDto[] };

type Props = {
  target: CatalogPageTarget;
  /** The catalog's view; the page shows when it is this target's. */
  data: LibraryDataDto | undefined;
  currentTrackId: string | null;
  isPlaying: boolean;
  pendingDownloads: ReadonlySet<string>;
  error: string | null;
  onBack: () => void;
  onPlay: (track: TrackRowDto) => void;
  onPlayAll: (shuffled: boolean) => void;
  onDownload: (track: TrackRowDto) => void;
};

/** The catalog's data when it shows `target`, else `null`. */
export function pageData(target: CatalogPageTarget, data: LibraryDataDto | undefined) {
  if (target.kind === "album" && data?.kind === "albumDetail" && data.albumId === target.id) {
    return data;
  }
  if (target.kind === "artist" && data?.kind === "artistDetail" && data.artistId === target.id) {
    return data;
  }
  return null;
}

/** The tracks of the page, in order. */
export function pageTracks(page: ReturnType<typeof pageData>): TrackRowDto[] {
  if (page == null) return [];
  if (page.kind === "albumDetail") return page.tracks;
  return [
    ...page.sections.albums.flatMap((album) => album.tracks),
    ...page.sections.looseTracks,
  ];
}

export default function CatalogPage(props: Props) {
  const { target, data, error, onBack } = props;
  const page = pageData(target, data);
  const tracks = pageTracks(page);
  const playable = tracks.some((track) => track.availability === "readyLocal");

  let sections: Section[] = [];
  let artworkPath: string | null = null;
  let title = target.title;
  let subtitle = "";
  if (page?.kind === "albumDetail") {
    sections = [{ album: null, data: page.tracks }];
    artworkPath = page.album?.artworkPath ?? null;
    title = page.album?.albumTitle || title;
    subtitle = [page.album?.artistName, countLabel(page.tracks.length, "track")]
      .filter(Boolean)
      .join(" · ");
  } else if (page?.kind === "artistDetail") {
    sections = page.sections.albums.map((album) => ({
      album: album.album,
      data: album.tracks,
    }));
    if (page.sections.looseTracks.length > 0) {
      sections.push({ album: null, data: page.sections.looseTracks });
    }
    title = page.artist?.artistName || title;
    subtitle = [
      countLabel(page.artist?.albumCount ?? 0, "album"),
      countLabel(page.artist?.trackCount ?? tracks.length, "track"),
    ].join(" · ");
  }

  const failed = page == null && data?.kind === "error" ? data : null;

  return (
    <View style={styles.screen}>
      <View style={styles.topBar}>
        <Pressable
          accessibilityRole="button"
          accessibilityLabel="Back to search"
          hitSlop={8}
          onPress={onBack}
          style={({ pressed }) => [styles.backButton, pressed && styles.pressed]}
        >
          <Svg width={20} height={20} viewBox="0 0 24 24" fill="none">
            <Path d="M15 5l-7 7 7 7" stroke="#F4F7F5" strokeWidth={2} strokeLinecap="round" strokeLinejoin="round" />
          </Svg>
          <Text style={styles.backText}>Search</Text>
        </Pressable>
      </View>

      {page == null ? (
        <View style={styles.centered}>
          {failed != null ? (
            <>
              <Text style={styles.errorTitle}>{failed.title}</Text>
              <Text style={styles.muted}>{failed.message}</Text>
            </>
          ) : error != null ? (
            <Text accessibilityRole="alert" style={styles.error}>{error}</Text>
          ) : (
            <ActivityIndicator color="#F4F7F5" />
          )}
        </View>
      ) : (
        <SectionList
          sections={sections}
          keyExtractor={(track) => track.id}
          stickySectionHeadersEnabled={false}
          contentContainerStyle={styles.listContent}
          ListHeaderComponent={
            <View style={styles.header}>
              {target.kind === "album" ? (
                <Artwork path={artworkPath} size={88} />
              ) : null}
              <View style={styles.headerText}>
                <Text numberOfLines={2} style={styles.title}>{title}</Text>
                {subtitle ? <Text numberOfLines={1} style={styles.muted}>{subtitle}</Text> : null}
                <View style={styles.playRow}>
                  <PlayButton label="Play" disabled={!playable} onPress={() => props.onPlayAll(false)} />
                  <PlayButton label="Random" disabled={!playable} onPress={() => props.onPlayAll(true)} />
                </View>
                {!playable && tracks.length > 0 ? (
                  <Text style={styles.muted}>Download a track to play it.</Text>
                ) : null}
                {error ? <Text accessibilityRole="alert" style={styles.error}>{error}</Text> : null}
              </View>
            </View>
          }
          renderSectionHeader={({ section }) =>
            section.album != null ? <AlbumHeader album={section.album} /> : null
          }
          renderItem={({ item }) => (
            <TrackRow
              track={item}
              highlighted={item.id === target.highlightTrackId}
              current={item.id === props.currentTrackId}
              playing={props.isPlaying}
              downloading={props.pendingDownloads.has(item.id)}
              onPlay={props.onPlay}
              onDownload={props.onDownload}
            />
          )}
          ListEmptyComponent={<Text style={[styles.muted, styles.empty]}>No tracks.</Text>}
        />
      )}
    </View>
  );
}

function countLabel(count: number, noun: string) {
  return `${count} ${noun}${count === 1 ? "" : "s"}`;
}

function Artwork({ path, size }: { path: string | null; size: number }) {
  const box = { width: size, height: size };
  return path ? (
    <Image source={{ uri: imageUri(path) }} style={[styles.artwork, box]} />
  ) : (
    <View style={[styles.artwork, box]} />
  );
}

function PlayButton({ label, disabled, onPress }: { label: string; disabled: boolean; onPress: () => void }) {
  return (
    <Pressable
      accessibilityRole="button"
      disabled={disabled}
      onPress={onPress}
      style={({ pressed }) => [styles.playButton, pressed && styles.pressed, disabled && styles.disabled]}
    >
      <Text style={styles.playButtonText}>{label}</Text>
    </Pressable>
  );
}

function AlbumHeader({ album }: { album: AlbumRowDto }) {
  return (
    <View style={styles.albumHeader}>
      <Artwork path={album.artworkPath} size={40} />
      <View style={styles.headerText}>
        <Text numberOfLines={1} style={styles.rowTitle}>{album.albumTitle}</Text>
        <Text numberOfLines={1} style={styles.rowSubtitle}>{countLabel(album.trackCount, "track")}</Text>
      </View>
    </View>
  );
}

const TrackRow = React.memo(function TrackRow({
  track,
  highlighted,
  current,
  playing,
  downloading,
  onPlay,
  onDownload,
}: {
  track: TrackRowDto;
  highlighted: boolean;
  current: boolean;
  playing: boolean;
  downloading: boolean;
  onPlay: (track: TrackRowDto) => void;
  onDownload: (track: TrackRowDto) => void;
}) {
  const local = track.availability === "readyLocal";
  return (
    <Pressable
      // Only what is on this phone plays; other rows only download.
      disabled={!local}
      accessibilityLabel={local ? `Play ${track.title}` : track.title}
      onPress={() => onPlay(track)}
      style={({ pressed }) => [
        styles.trackRow,
        highlighted && styles.highlighted,
        pressed && styles.pressed,
      ]}
    >
      <View style={styles.trackIcon}>
        {local ? (
          <Svg width={14} height={14} viewBox="0 0 24 24" fill="none">
            {current && playing ? (
              <Path d="M6 4h4v16H6zM14 4h4v16h-4z" fill="#4ADE80" />
            ) : (
              <Path d="M5 3l14 9-14 9V3Z" fill={current ? "#4ADE80" : "#8A9B8E"} />
            )}
          </Svg>
        ) : null}
      </View>
      <View style={styles.headerText}>
        <Text numberOfLines={1} style={[styles.rowTitle, current && styles.currentText, !local && styles.remoteText]}>
          {track.title || "Unknown title"}
        </Text>
        <Text numberOfLines={1} style={styles.rowSubtitle}>{track.artist || "Unknown artist"}</Text>
      </View>
      <Text style={styles.duration}>{track.durationLabel}</Text>
      <View style={styles.trackAction}>
        {downloading || track.availability === "downloading" ? (
          <ActivityIndicator size="small" color="#7E8895" />
        ) : local ? (
          <Svg width={14} height={14} viewBox="0 0 24 24" fill="none">
            <Path d="M5 12l5 5L20 7" stroke="#4ADE80" strokeWidth={2.5} strokeLinecap="round" strokeLinejoin="round" />
          </Svg>
        ) : track.availability === "missing" ? (
          <Text style={styles.rowSubtitle}>Missing</Text>
        ) : (
          <Pressable
            accessibilityRole="button"
            accessibilityLabel={`Download ${track.title}`}
            hitSlop={10}
            onPress={() => onDownload(track)}
          >
            <Svg width={18} height={18} viewBox="0 0 24 24" fill="none">
              <Path d="M12 4v11M7 10l5 5 5-5M5 20h14" stroke="#A8B0BA" strokeWidth={2} strokeLinecap="round" strokeLinejoin="round" />
            </Svg>
          </Pressable>
        )}
      </View>
    </Pressable>
  );
});

const styles = StyleSheet.create({
  screen: { flex: 1, backgroundColor: "#101214" },
  topBar: {
    borderBottomColor: "#2C3440",
    borderBottomWidth: 1,
    paddingHorizontal: 10,
    paddingVertical: 8,
  },
  backButton: { alignSelf: "flex-start", flexDirection: "row", alignItems: "center", gap: 4, padding: 6 },
  backText: { color: "#F4F7F5", fontSize: 15, fontWeight: "600" },
  centered: { flex: 1, alignItems: "center", justifyContent: "center", gap: 12, padding: 24 },
  listContent: { paddingBottom: 24 },
  header: { flexDirection: "row", gap: 14, padding: 16 },
  headerText: { flex: 1, minWidth: 0, gap: 4 },
  title: { color: "#F4F7F5", fontSize: 20, fontWeight: "700" },
  muted: { color: "#7E8895", fontSize: 13 },
  empty: { textAlign: "center", padding: 24 },
  error: { color: "#F87171", fontSize: 13 },
  errorTitle: { color: "#F4F7F5", fontSize: 16, fontWeight: "600" },
  playRow: { flexDirection: "row", gap: 8, marginTop: 6 },
  playButton: {
    backgroundColor: "#1E2329",
    borderColor: "#2C3440",
    borderRadius: 8,
    borderWidth: 1,
    paddingHorizontal: 16,
    paddingVertical: 8,
  },
  playButtonText: { color: "#F4F7F5", fontSize: 14, fontWeight: "600" },
  artwork: { backgroundColor: "#1E2329", borderRadius: 6 },
  albumHeader: {
    alignItems: "center",
    borderTopColor: "#2C3440",
    borderTopWidth: 1,
    flexDirection: "row",
    gap: 12,
    marginTop: 8,
    paddingHorizontal: 16,
    paddingVertical: 10,
  },
  trackRow: {
    alignItems: "center",
    flexDirection: "row",
    gap: 10,
    minHeight: 56,
    paddingHorizontal: 16,
    paddingVertical: 8,
  },
  highlighted: { backgroundColor: "#1A2420" },
  trackIcon: { width: 16, alignItems: "center" },
  rowTitle: { color: "#F4F7F5", fontSize: 15 },
  rowSubtitle: { color: "#7E8895", fontSize: 12 },
  currentText: { color: "#4ADE80" },
  remoteText: { color: "#A8B0BA" },
  duration: { color: "#7E8895", fontSize: 12, fontVariant: ["tabular-nums"] },
  trackAction: { width: 28, alignItems: "center" },
  pressed: { opacity: 0.6 },
  disabled: { opacity: 0.4 },
});
