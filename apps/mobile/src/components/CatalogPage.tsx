import React, { useEffect, useRef, useState } from "react";
import {
  ActivityIndicator,
  Image,
  Pressable,
  SectionList,
  StyleSheet,
  Text,
  useWindowDimensions,
  View,
} from "react-native";
import PlayBar from "./PlayBar";
import ScreenHeader, { GUTTER } from "./ScreenHeader";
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
import { imageUri, useApp } from "@/src/tape/useAppSnapshot";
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
  /** A screen over the tabs hides this page: it neither goes back nor retargets meanwhile. */
  covered: boolean;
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
  const { target, data, onBack, covered } = props;
  // A command the core refused (a tag renamed to nothing, a delete that
  // failed) only shows in its status.
  const status = useApp()?.status.lastError ?? null;
  const error = props.error ?? status;
  const page = pageData(target, data);
  const tracks = pageTracks(page);
  const playable = tracks.some((track) => track.file === "local");
  const [actions, setActions] = useState<ActionsTarget | null>(null);

  const { width } = useWindowDimensions();
  let sections: Section[] = [];
  let artworkPath: string | null = null;
  let title = target.title;
  // The album's artist, over the facts.
  let lead: string | null = null;
  let subtitle = "";
  let files = null;
  if (page?.kind === "albumDetail") {
    sections = [{ album: null, data: page.tracks }];
    artworkPath = page.album?.artworkPath ?? null;
    title = page.album?.albumTitle || title;
    files = page.album?.files ?? null;
    lead = page.album?.artistName || null;
    subtitle = [page.year, plural(page.tracks.length, "track"), page.lengthLabel]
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

  // A page that was shown and is no longer in the data (removed by a sync)
  // goes back instead of waiting for it. Not while a screen covers the tab.
  const pageKey = `${target.kind}:${target.id}`;
  const shownKey = useRef<string | null>(null);
  const noPage = page == null;
  const waiting = noPage && failed == null && error == null;
  useEffect(() => {
    if (covered) return;
    if (!noPage) shownKey.current = pageKey;
    else if (waiting && shownKey.current === pageKey) onBack();
  }, [covered, noPage, waiting, pageKey, onBack]);

  return (
    <View style={styles.screen}>
      <ScreenHeader
        title={title}
        onBack={onBack}
        backLabel={props.backLabel}
        trailing={<DownloadsButton />}
      />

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
        <>
          <SectionList
            sections={sections}
            keyExtractor={(track) => track.id}
            stickySectionHeadersEnabled={false}
            contentContainerStyle={styles.listContent}
            ListHeaderComponent={
              // They scroll away with the tracks.
              <>
                <View style={styles.top}>
                  {target.kind === "album" ? (
                    <Artwork path={artworkPath} size={Math.round(width * COVER_SHARE)} />
                  ) : null}
                  <View style={styles.facts}>
                    {lead ? <Text numberOfLines={1} style={styles.lead}>{lead}</Text> : null}
                    {subtitle ? <Text numberOfLines={1} style={styles.subtitle}>{subtitle}</Text> : null}
                  </View>
                  {files != null ? <CollectionButton scope={scope} name={title} files={files} /> : null}
                  {error ? <Text accessibilityRole="alert" style={styles.error}>{error}</Text> : null}
                </View>
                <PlayBar
                  disabled={!playable}
                  onPlay={() => props.onPlayAll(false)}
                  onShuffle={() => props.onPlayAll(true)}
                />
                <View style={styles.divider} />
              </>
            }
            renderSectionHeader={({ section }) =>
              section.album != null ? (
                <AlbumHeader album={section.album} onLongPress={setActions} />
              ) : null
            }
            renderItem={({ item }) => (
              <TrackRow
                track={item}
                // An album's tracks go by their number, and name their artist
                // only where it is not the album's.
                number={target.kind === "album" ? item.trackNumber : undefined}
                showArtist={target.kind !== "album" || item.artist !== lead}
                highlighted={item.id === target.highlightTrackId}
                current={item.id === props.currentTrackId}
                playing={props.isPlaying}
                onPlay={props.onPlay}
                onLongPress={setActions}
              />
            )}
            ListEmptyComponent={<Text style={[styles.muted, styles.empty]}>No tracks.</Text>}
          />
        </>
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
      onLongPress={() => onLongPress({ scope: { kind: "album", id: albumId }, name: album.albumTitle })}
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
  number,
  showArtist,
  highlighted,
  current,
  playing,
  onPlay,
  onLongPress,
}: {
  track: TrackRowDto;
  /** On an album page: its number there (`null` untagged); elsewhere none. */
  number: number | null | undefined;
  showArtist: boolean;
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
      <View style={[styles.trackIcon, number !== undefined && styles.trackNumber]}>
        {local && (current || number === undefined) ? (
          <SharedIcon
            name={current && playing ? "pause" : "play"}
            size={current ? 14 : 12}
            color={current ? colors.accent : colors.faint}
          />
        ) : number != null ? (
          <Text style={styles.number}>{number}</Text>
        ) : null}
      </View>
      <View style={styles.headerText}>
        <Text numberOfLines={1} style={[styles.rowTitle, current && styles.currentText, !local && styles.remoteText]}>
          {track.title || "Unknown title"}
        </Text>
        {showArtist ? (
          <Text numberOfLines={1} style={styles.rowSubtitle}>{track.artist || "Unknown artist"}</Text>
        ) : null}
      </View>
      <Text style={styles.duration}>{track.durationLabel}</Text>
      <View style={styles.trackAction}>
        <TrackFileIcon track={track} />
      </View>
    </Pressable>
  );
});

/** An album's cover takes this share of the screen's width, centered. */
const COVER_SHARE = 0.6;

const styles = StyleSheet.create({
  screen: { flex: 1, backgroundColor: "#101214" },
  centered: { flex: 1, alignItems: "center", justifyContent: "center", gap: 12, padding: 24 },
  listContent: { paddingBottom: 24 },
  top: { alignItems: "center", gap: 12, paddingHorizontal: GUTTER, paddingTop: 8 },
  facts: { alignItems: "center", gap: 4 },
  lead: { color: colors.text, fontSize: 16, fontWeight: "600" },
  subtitle: { color: colors.secondary, fontSize: 13 },
  divider: { backgroundColor: colors.line, height: StyleSheet.hairlineWidth },
  headerText: { flex: 1, minWidth: 0, gap: 4 },
  muted: { color: "#7E8895", fontSize: 13 },
  empty: { textAlign: "center", padding: 24 },
  error: { color: "#F87171", fontSize: 13 },
  errorTitle: { color: "#F4F7F5", fontSize: 16, fontWeight: "600" },
  artwork: { backgroundColor: "#1E2329", borderRadius: 8 },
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
  trackNumber: { width: 22 },
  number: { color: colors.muted, fontSize: 13, fontVariant: ["tabular-nums"] },
  rowTitle: { color: "#F4F7F5", fontSize: 15 },
  rowSubtitle: { color: "#7E8895", fontSize: 12 },
  currentText: { color: colors.accent },
  remoteText: { color: "#7E8895" },
  duration: { color: "#7E8895", fontSize: 12, fontVariant: ["tabular-nums"] },
  trackAction: { width: 28, alignItems: "center" },
  pressed: { opacity: 0.6 },
});
