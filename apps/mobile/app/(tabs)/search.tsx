import React, { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { ActivityIndicator, BackHandler, Image, Keyboard, Pressable, SectionList, View } from "react-native";
import { Text, TextInput } from "@/src/components/Text";
import Svg, { Circle, Path } from "react-native-svg";

import { albumSubject, CatalogMenu, menuAt, trackSubject, type MenuTarget } from "@/src/components/CatalogMenu";
import CatalogPage, { useShownPage, type CatalogPageTarget } from "@/src/components/CatalogPage";
import SharedIcon from "@/src/components/SharedIcon";
import { PageLayers } from "@/src/components/PageLayer";
import ScreenHeader from "@/src/components/ScreenHeader";
import { tapeMobileClient } from "@/src/tape/client";
import { useTabFocus, useTabRoot } from "@/src/tape/useTabFocus";
import type { SearchDto, TrackRowDto } from "@/src/tape/types";
import { errorMessage, imageUri, useAppSnapshot } from "@/src/tape/useAppSnapshot";
import { makeStyles, useColors } from "@/src/components/theme";

/** A section shows this many results until it is expanded (as on desktop). */
const PREVIEW_ITEMS = 5;

type SectionKind = "artists" | "albums" | "tracks";
const SECTIONS: { kind: SectionKind; title: string }[] = [
  { kind: "artists", title: "Artists" },
  { kind: "albums", title: "Albums" },
  { kind: "tracks", title: "Tracks" },
];

type Row =
  | { kind: "artist"; item: SearchDto["artists"][number] }
  | { kind: "album"; item: SearchDto["albums"][number] }
  | { kind: "track"; item: SearchDto["tracks"][number] }
  | { kind: "more"; section: SectionKind; hidden: number };

type ResultSection = { kind: SectionKind; title: string; data: Row[] };

const EMPTY_SEARCH: SearchDto = { query: "", artists: [], albums: [], tracks: [] };
const NONE_EXPANDED: readonly SectionKind[] = [];

export default function SearchScreen() {
  const colors = useColors();
  const styles = useStyles();
  const snapshot = useAppSnapshot();
  const app = snapshot.state?.state === "home" ? snapshot.state.app : null;

  const [text, setText] = useState("");
  const [typing, setTyping] = useState(false);
  const [searchError, setSearchError] = useState<string | null>(null);
  // The sections expanded, for the answer to `query` only.
  const [expanded, setExpanded] = useState<{ query: string; sections: SectionKind[] }>({
    query: "",
    sections: [],
  });
  const [page, setPage] = useState<CatalogPageTarget | null>(null);
  const [menu, setMenu] = useState<MenuTarget | null>(null);
  const [pageError, setPageError] = useState<string | null>(null);
  // The album open over an artist's page, for the page it was opened on.
  const [opened, setOpened] = useState<{ on: CatalogPageTarget; album: CatalogPageTarget } | null>(null);
  const album = opened != null && opened.on === page ? opened.album : null;
  // The page stays while another tab or a screen over the tabs is shown, and
  // comes back with the tab; its button, pressed here, closes it.
  const focus = useTabFocus();
  useTabRoot(() => setPage(null));
  const focused = focus === "here";
  const inputRef = useRef<React.ComponentRef<typeof TextInput>>(null);

  // The app answers the text typed last; an answer to another text is stale.
  const answer = app?.search ?? EMPTY_SEARCH;
  const pending = text !== "" && answer.query !== text;
  const shown = text === "" ? EMPTY_SEARCH : answer;

  // The status error when a search was sent: a new one appearing while the
  // answer is awaited is that search's failure.
  const statusError = app?.status.lastError ?? null;
  const [errorAtSearch, setErrorAtSearch] = useState<string | null>(null);
  const shownError =
    searchError ?? (pending && statusError !== errorAtSearch ? statusError : null);

  const search = (next: string) => {
    setSearchError(null);
    setErrorAtSearch(statusError);
    tapeMobileClient.search(next).catch((error) => setSearchError(errorMessage(error)));
  };

  // Like the desktop palette opening: the app publishes only answers that
  // differ from the last one, so start from the empty text's answer.
  const started = useRef(false);
  useEffect(() => {
    if (app == null || started.current) return;
    started.current = true;
    tapeMobileClient.search(text).catch((error) => setSearchError(errorMessage(error)));
  }, [app, text]);

  const changeText = (next: string) => {
    setText(next);
    search(next);
  };

  // A new answer shows each section folded, as on desktop.
  const expandedNow = expanded.query === answer.query ? expanded.sections : NONE_EXPANDED;
  const sections = useMemo(() => resultSections(shown, expandedNow), [shown, expandedNow]);
  const hasResults = sections.length > 0;

  // --- Album and artist pages ---------------------------------------------
  // A page shows the catalog's album or artist view, which the Library tab
  // shares. While this tab is away or no page is open, the library listing
  // it showed before comes back.

  useEffect(() => {
    if (!focused) inputRef.current?.blur();
  }, [focused]);

  // The input is focused as the tab is entered on its results: not as a page
  // closes (the results it kept under the page come back without the
  // keyboard), nor when the tab comes back to an open page.
  const pageOpen = useRef(page != null);
  useEffect(() => {
    pageOpen.current = page != null;
  });
  const entered = focused && app != null;
  useEffect(() => {
    if (!entered || pageOpen.current) return;
    // Wait until the input is mounted.
    const frame = requestAnimationFrame(() => inputRef.current?.focus());
    return () => cancelAnimationFrame(frame);
  }, [entered]);

  // The catalog shows this tab's page while the tab is there.
  useShownPage(app != null && focus === "here", album ?? page, app?.library.data, (error) => setPageError(errorMessage(error)));

  const openPage = useCallback((target: CatalogPageTarget) => {
    Keyboard.dismiss();
    setPageError(null);
    setPage(target);
  }, []);

  const closePage = useCallback(() => {
    setPageError(null);
    setPage(null);
  }, []);

  useEffect(() => {
    if (!focused || page == null) return;
    // Back closes the album over an artist's page first, then the page.
    const subscription = BackHandler.addEventListener("hardwareBackPress", () => {
      if (album != null) setOpened(null);
      else closePage();
      return true;
    });
    return () => subscription.remove();
  }, [closePage, focused, page, album]);

  const activate = (row: Row) => {
    switch (row.kind) {
      case "artist":
        openPage({ kind: "artist", id: row.item.id, title: row.item.name });
        break;
      case "album":
        openPage({ kind: "album", id: row.item.id, title: row.item.title });
        break;
      case "track":
        // Every track opens its album, including the unknown-album group.
        openPage(
          { kind: "album", id: row.item.albumId, title: row.item.title, highlightTrackId: row.item.id },
        );
        break;
      case "more":
        setExpanded({ query: answer.query, sections: [...expandedNow, row.section] });
        break;
    }
  };

  const playTrack = useCallback((track: TrackRowDto) => {
    // Rows that are not on this phone have no play action (never streams).
    if (track.file !== "local") return;
    tapeMobileClient.playTrack(track.id).catch((error) => setPageError(errorMessage(error)));
  }, []);

  const catalogVersion = app?.library.version ?? null;
  const playAll = useCallback(
    (shuffled: boolean) => {
      if (catalogVersion == null) return;
      tapeMobileClient
        .playView(catalogVersion, shuffled)
        .catch((error) => setPageError(errorMessage(error)));
    },
    [catalogVersion],
  );

  // --- Rendering -----------------------------------------------------------
  if (app == null) {
    return (
      <View style={styles.screen}>
        <ScreenHeader title="Search" />
        <View style={styles.centered}>
          {snapshot.error != null ? (
            <>
              <Text style={styles.title}>Unable to start Tape</Text>
              <Text accessibilityRole="alert" style={styles.error}>{snapshot.error}</Text>
              <Pressable accessibilityRole="button" onPress={() => void snapshot.refresh()}>
                <Text style={styles.muted}>Try again</Text>
              </Pressable>
            </>
          ) : snapshot.state == null || snapshot.state.state === "loading" ? (
            <ActivityIndicator color={colors.text} />
          ) : (
            <Text style={styles.muted}>Open a library to search it.</Text>
          )}
        </View>
      </View>
    );
  }

  return (
    <View style={styles.screen}>
      {/* The page opens over the results, which keep their scroll for the way back. */}
      <PageLayers
        onBack={closePage}
        under={
          <>
            <ScreenHeader title="Search" />
            <View style={styles.searchRow}>
            <View style={styles.searchBar}>
              <Svg width={18} height={18} viewBox="0 0 24 24" fill="none">
                <Circle cx={11} cy={11} r={7} stroke={colors.muted} strokeWidth={2} />
                <Path d="M16.5 16.5L21 21" stroke={colors.muted} strokeWidth={2} strokeLinecap="round" />
              </Svg>
              <TextInput
                ref={inputRef}
                value={text}
                onChangeText={changeText}
                placeholder="Artists, albums and tracks"
                placeholderTextColor={colors.muted}
                style={styles.input}
                autoCapitalize="none"
                autoCorrect={false}
                spellCheck={false}
                returnKeyType="search"
                accessibilityLabel="Search the library"
                selectionColor={colors.accent}
                onFocus={() => setTyping(true)}
                onBlur={() => setTyping(false)}
              />
              {pending ? <ActivityIndicator size="small" color={colors.muted} /> : null}
              {text !== "" ? (
                <Pressable
                  accessibilityRole="button"
                  accessibilityLabel="Clear search"
                  hitSlop={10}
                  onPress={() => {
                    changeText("");
                    inputRef.current?.focus();
                  }}
                  style={styles.clearButton}
                >
                  <Svg width={12} height={12} viewBox="0 0 24 24" fill="none">
                    <Path d="M6 6l12 12M18 6L6 18" stroke={colors.background} strokeWidth={3} strokeLinecap="round" />
                  </Svg>
                </Pressable>
              ) : null}
            </View>
            {/* The keyboard hides the tab bar and the player: this gives them back. */}
            {typing ? (
              <Pressable
                accessibilityRole="button"
                accessibilityLabel="Hide the keyboard"
                hitSlop={8}
                onPress={() => Keyboard.dismiss()}
                style={({ pressed }) => [styles.doneButton, pressed && styles.pressed]}
              >
                <Text style={styles.doneText}>Done</Text>
              </Pressable>
            ) : null}
            </View>

            {shownError != null ? (
              <Text accessibilityRole="alert" style={[styles.error, styles.banner]}>{shownError}</Text>
            ) : null}

            {hasResults ? (
              <SectionList
                sections={sections}
                keyExtractor={rowKey}
                keyboardShouldPersistTaps="handled"
                keyboardDismissMode="on-drag"
                stickySectionHeadersEnabled={false}
                contentContainerStyle={styles.listContent}
                style={pending ? styles.stale : null}
                renderSectionHeader={({ section }) => (
                  <Text style={styles.sectionTitle}>{section.title}</Text>
                )}
                renderItem={({ item }) => <ResultRow row={item} onPress={activate} onMenu={setMenu} />}
              />
            ) : (
              <Pressable accessible={false} onPress={() => Keyboard.dismiss()} style={styles.centered}>
                {text === "" ? (
                  <Text style={styles.muted}>Search artists, albums and tracks</Text>
                ) : pending ? null : (
                  <Text style={styles.muted}>No results for “{text}”</Text>
                )}
              </Pressable>
            )}
          </>
        }
      >
        {page != null ? (
          <CatalogPage
            key={`${page.kind}:${page.id}`}
            target={page}
            data={app.library.data}
            currentTrackId={app.player?.trackId ?? null}
            isPlaying={app.player?.status === "playing"}
            error={pageError}
            covered={focus !== "here"}
            backLabel="Search"
            onBack={closePage}
            album={album}
            onAlbum={(next) => setOpened(next != null && page != null ? { on: page, album: next } : null)}
            onOpen={openPage}
            onPlay={playTrack}
            onPlayAll={playAll}
          />
        ) : null}
      </PageLayers>
      <CatalogMenu
        target={menu}
        onOpen={openPage}
        onClose={() => setMenu(null)}
      />
    </View>
  );
}

function resultSections(search: SearchDto, expanded: readonly SectionKind[]): ResultSection[] {
  const rowsOf = (kind: SectionKind): Row[] => {
    switch (kind) {
      case "artists":
        return search.artists.map((item) => ({ kind: "artist", item }));
      case "albums":
        return search.albums.map((item) => ({ kind: "album", item }));
      case "tracks":
        return search.tracks.map((item) => ({ kind: "track", item }));
    }
  };
  return SECTIONS.flatMap(({ kind, title }) => {
    const rows = rowsOf(kind);
    if (rows.length === 0) return [];
    const shown = expanded.includes(kind) ? rows : rows.slice(0, PREVIEW_ITEMS);
    const data: Row[] =
      shown.length < rows.length
        ? [...shown, { kind: "more", section: kind, hidden: rows.length - shown.length }]
        : shown;
    return [{ kind, title, data }];
  });
}

function rowKey(row: Row) {
  return row.kind === "more" ? `more:${row.section}` : `${row.kind}:${row.item.id}`;
}

/** A result: a tap opens it; a long press on an album or a track opens its menu. */
function ResultRow({
  row,
  onPress,
  onMenu,
}: {
  row: Row;
  onPress: (row: Row) => void;
  onMenu: (menu: MenuTarget) => void;
}) {
  const colors = useColors();
  const styles = useStyles();
  if (row.kind === "more") {
    return (
      <Pressable
        accessibilityRole="button"
        onPress={() => onPress(row)}
        style={({ pressed }) => [styles.row, pressed && styles.pressed]}
      >
        <Text style={styles.moreText}>Show {row.hidden} more…</Text>
      </Pressable>
    );
  }

  const [title, detail, artwork] =
    row.kind === "artist"
      ? [row.item.name, "Artist", null]
      : row.kind === "album"
        ? [row.item.title, row.item.artist, row.item.artworkPath]
        : [row.item.title, row.item.artist, row.item.artworkPath];

  return (
    <Pressable
      accessibilityRole="button"
      accessibilityLabel={`${title}, ${detail}`}
      onPress={() => onPress(row)}
      onLongPress={
        row.kind === "album"
          ? (event) => onMenu(menuAt(albumSubject(row.item.id, row.item.title, row.item.artist, row.item.artworkPath), event))
          : row.kind === "track"
            ? (event) => onMenu(menuAt(trackSubject(row.item), event))
            : undefined
      }
      style={({ pressed }) => [styles.row, pressed && styles.pressed]}
    >
      {row.kind === "artist" ? (
        <View style={[styles.thumb, styles.artistThumb]}>
          <SharedIcon name="person" size={18} color={colors.secondary} />
        </View>
      ) : artwork ? (
        <Image source={{ uri: imageUri(artwork) }} style={styles.thumb} />
      ) : (
        <View style={styles.thumb} />
      )}
      <View style={styles.rowText}>
        <Text numberOfLines={1} style={styles.rowTitle}>{title || "Unknown"}</Text>
        <Text numberOfLines={1} style={styles.rowDetail}>{detail}</Text>
      </View>
    </Pressable>
  );
}

const useStyles = makeStyles((colors) => ({
  screen: { flex: 1, backgroundColor: colors.background },
  centered: { flex: 1, alignItems: "center", justifyContent: "center", gap: 12, padding: 24 },
  searchRow: {
    alignItems: "center",
    flexDirection: "row",
    gap: 4,
    marginBottom: 12,
    paddingLeft: 16,
    paddingRight: 6,
  },
  searchBar: {
    alignItems: "center",
    backgroundColor: colors.raised,
    borderColor: colors.line,
    borderRadius: 10,
    borderWidth: 1,
    flex: 1,
    flexDirection: "row",
    gap: 8,
    marginRight: 10,
    paddingHorizontal: 12,
  },
  doneButton: { justifyContent: "center", minHeight: 44, paddingHorizontal: 10, marginLeft: -10 },
  doneText: { color: colors.accent, fontSize: 16, fontWeight: "600" },
  input: { flex: 1, color: colors.text, fontSize: 16, minHeight: 44, paddingVertical: 8 },
  clearButton: {
    alignItems: "center",
    backgroundColor: colors.muted,
    borderRadius: 10,
    height: 20,
    justifyContent: "center",
    width: 20,
  },
  banner: { paddingHorizontal: 16, paddingBottom: 8 },
  listContent: { paddingBottom: 24 },
  stale: { opacity: 0.6 },
  sectionTitle: {
    color: colors.muted,
    fontSize: 12,
    fontWeight: "600",
    letterSpacing: 0.6,
    paddingHorizontal: 16,
    paddingBottom: 4,
    paddingTop: 14,
    textTransform: "uppercase",
  },
  row: {
    alignItems: "center",
    flexDirection: "row",
    gap: 12,
    minHeight: 56,
    paddingHorizontal: 16,
    paddingVertical: 8,
  },
  thumb: { backgroundColor: colors.raised, borderRadius: 6, height: 40, width: 40 },
  artistThumb: { alignItems: "center", borderRadius: 20, justifyContent: "center" },
  rowText: { flex: 1, minWidth: 0, gap: 2 },
  rowTitle: { color: colors.text, fontSize: 15 },
  rowDetail: { color: colors.muted, fontSize: 12 },
  moreText: { color: colors.secondary, fontSize: 14, paddingLeft: 52 },
  title: { color: colors.text, fontSize: 16, fontWeight: "600" },
  muted: { color: colors.muted, fontSize: 14, textAlign: "center" },
  error: { color: colors.error, fontSize: 13 },
  pressed: { opacity: 0.6 },
}));
