import React, { useState } from "react";
import {
  ActivityIndicator,
  Image,
  Pressable,
  SectionList,
  StyleSheet,
  Text,
  View,
} from "react-native";
import Pill from "./Pill";
import SharedIcon from "./SharedIcon";
import { colors } from "./theme";

import {
  act,
  CollectionBadge,
  CollectionButton,
  DownloadsButton,
  FileActions,
  fileLabel,
  TrackFileIcon,
  type ActionsTarget,
} from "@/src/components/Downloads";
import { pressFile } from "@/src/tape/downloads";
import { plural } from "@/src/tape/format";
import { imageUri } from "@/src/tape/useAppSnapshot";
import type {
  AlbumRowDto,
  LibraryDataDto,
  TrackRowDto,
} from "@/src/tape/types";

/** An album or artist page. */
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
  error: string | null;
  /** Where the back button goes: "Search", "Library". */
  backLabel: string;
  onBack: () => void;
  onPlay: (track: TrackRowDto) => void;
  onPlayAll: (shuffled: boolean) => void;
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
  const playable = tracks.some((track) => track.file === "local");
  const [actions, setActions] = useState<ActionsTarget | null>(null);

  let sections: Section[] = [];
  let artworkPath: string | null = null;
  let title = target.title;
  let subtitle = "";
  let files = null;
  if (page?.kind === "albumDetail") {
    sections = [{ album: null, data: page.tracks }];
    artworkPath = page.album?.artworkPath ?? null;
    title = page.album?.albumTitle || title;
    files = page.album?.files ?? null;
    subtitle = [page.album?.artistName, plural(page.tracks.length, "track")]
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
    files = page.artist?.files ?? null;
    subtitle = [
      plural(page.artist?.albumCount ?? 0, "album"),
      plural(page.artist?.files.tracks ?? tracks.length, "track"),
    ].join(" · ");
  }

  const failed = page == null && data?.kind === "error" ? data : null;
  const scope = { kind: target.kind, id: target.id } as const;

  return (
    <View style={styles.screen}>
      <View style={styles.topBar}>
        <Pressable
          accessibilityRole="button"
          accessibilityLabel={`Back to ${props.backLabel}`}
          hitSlop={8}
          onPress={onBack}
          style={({ pressed }) => [styles.backButton, pressed && styles.pressed]}
        >
          <View style={{ transform: [{ rotate: "180deg" }] }}><SharedIcon name="chevron" /></View>
          <Text style={styles.backText}>{props.backLabel}</Text>
        </Pressable>
        <DownloadsButton />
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
              <View style={styles.headerRow}>
                {target.kind === "album" ? (
                  <Artwork path={artworkPath} size={88} />
                ) : null}
                <View style={styles.headerText}>
                  <Text numberOfLines={2} style={styles.title}>{title}</Text>
                  {subtitle ? <Text numberOfLines={1} style={styles.muted}>{subtitle}</Text> : null}
                  <View style={styles.playRow}>
                    <Pill icon="play" label="Play" primary disabled={!playable} onPress={() => props.onPlayAll(false)} />
                    <Pill icon="shuffle" label="Shuffle" disabled={!playable} onPress={() => props.onPlayAll(true)} />
                  </View>
                </View>
              </View>
              {files != null ? <CollectionButton scope={scope} name={title} files={files} /> : null}
              {error ? <Text accessibilityRole="alert" style={styles.error}>{error}</Text> : null}
            </View>
          }
          renderSectionHeader={({ section }) =>
            section.album != null ? (
              <AlbumHeader album={section.album} onLongPress={setActions} />
            ) : null
          }
          renderItem={({ item }) => (
            <TrackRow
              track={item}
              highlighted={item.id === target.highlightTrackId}
              current={item.id === props.currentTrackId}
              playing={props.isPlaying}
              onPlay={props.onPlay}
              onLongPress={setActions}
            />
          )}
          ListEmptyComponent={<Text style={[styles.muted, styles.empty]}>No tracks.</Text>}
        />
      )}
      <FileActions target={actions} onClose={() => setActions(null)} />
    </View>
  );
}

function Artwork({ path, size }: { path: string | null; size: number }) {
  const box = { width: size, height: size };
  return path ? (
    <Image source={{ uri: imageUri(path) }} style={[styles.artwork, box]} />
  ) : (
    <View style={[styles.artwork, box]} />
  );
}

function AlbumHeader({ album, onLongPress }: { album: AlbumRowDto; onLongPress: (target: ActionsTarget) => void }) {
  const albumId = album.albumId;
  return (
    <Pressable
      onLongPress={
        albumId == null
          ? undefined
          : () => onLongPress({ scope: { kind: "album", id: albumId }, name: album.albumTitle })
      }
      style={styles.albumHeader}
    >
      <Artwork path={album.artworkPath} size={40} />
      <View style={styles.headerText}>
        <Text numberOfLines={1} style={styles.rowTitle}>{album.albumTitle}</Text>
        <Text numberOfLines={1} style={styles.rowSubtitle}>{plural(album.files.tracks, "track")}</Text>
      </View>
      <CollectionBadge files={album.files} />
    </Pressable>
  );
}

const TrackRow = React.memo(function TrackRow({
  track,
  highlighted,
  current,
  playing,
  onPlay,
  onLongPress,
}: {
  track: TrackRowDto;
  highlighted: boolean;
  current: boolean;
  playing: boolean;
  onPlay: (track: TrackRowDto) => void;
  onLongPress: (target: ActionsTarget) => void;
}) {
  const local = track.file === "local";
  return (
    <Pressable
      // What is on this phone plays; a tap on another row acts on its file.
      accessibilityLabel={`${track.title}. ${local ? "Play" : fileLabel(track)}`}
      onPress={() => (local ? onPlay(track) : act(() => pressFile(track)))}
      onLongPress={() => onLongPress({ scope: { kind: "track", id: track.id }, name: track.title })}
      style={({ pressed }) => [
        styles.trackRow,
        highlighted && styles.highlighted,
        pressed && styles.pressed,
      ]}
    >
      <View style={styles.trackIcon}>
        {local ? (
          <SharedIcon
            name={current && playing ? "pause" : "play"}
            size={current ? 14 : 12}
            color={current ? colors.accent : colors.faint}
          />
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
        <TrackFileIcon track={track} />
      </View>
    </Pressable>
  );
});

const styles = StyleSheet.create({
  screen: { flex: 1, backgroundColor: "#101214" },
  topBar: {
    alignItems: "center",
    borderBottomColor: "#2C3440",
    borderBottomWidth: 1,
    flexDirection: "row",
    justifyContent: "space-between",
    paddingHorizontal: 10,
    paddingVertical: 8,
  },
  backButton: { flexDirection: "row", alignItems: "center", gap: 4, padding: 6 },
  backText: { color: "#F4F7F5", fontSize: 15, fontWeight: "600" },
  centered: { flex: 1, alignItems: "center", justifyContent: "center", gap: 12, padding: 24 },
  listContent: { paddingBottom: 24 },
  header: { gap: 14, padding: 16 },
  headerRow: { flexDirection: "row", gap: 14 },
  headerText: { flex: 1, minWidth: 0, gap: 4 },
  title: { color: "#F4F7F5", fontSize: 20, fontWeight: "700" },
  muted: { color: "#7E8895", fontSize: 13 },
  empty: { textAlign: "center", padding: 24 },
  error: { color: "#F87171", fontSize: 13 },
  errorTitle: { color: "#F4F7F5", fontSize: 16, fontWeight: "600" },
  playRow: { flexDirection: "row", gap: 8, marginTop: 6 },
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
  currentText: { color: colors.accent },
  remoteText: { color: "#7E8895" },
  duration: { color: "#7E8895", fontSize: 12, fontVariant: ["tabular-nums"] },
  trackAction: { width: 28, alignItems: "center" },
  pressed: { opacity: 0.6 },
});
