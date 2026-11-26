import React, { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  ActivityIndicator,
  BackHandler,
  Image,
  Keyboard,
  Pressable,
  SectionList,
  StyleSheet,
  Text,
  TextInput,
  View,
} from "react-native";
import Svg, { Circle, Path } from "react-native-svg";

import { colors } from "@/src/components/theme";
import CatalogPage, { type CatalogPageTarget } from "@/src/components/CatalogPage";
import { OverPage, UnderPage } from "@/src/components/PageLayer";
import ScreenHeader from "@/src/components/ScreenHeader";
import { tapeMobileClient } from "@/src/tape/client";
import { useTabFocus } from "@/src/tape/useTabFocus";
import type { SearchDto, TrackRowDto } from "@/src/tape/types";
import { errorMessage, imageUri, useAppSnapshot } from "@/src/tape/useAppSnapshot";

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
  const [pageError, setPageError] = useState<string | null>(null);
  // A screen over the tabs only covers this one, which keeps its page; another
  // tab closes it.
  const focus = useTabFocus(() => setPage(null));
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
  const shownPage = useRef<CatalogPageTarget | null>(null);

  useEffect(() => {
    if (!focused) inputRef.current?.blur();
  }, [focused]);

  // The input is focused as the tab is entered, not as a page closes: the
  // results it kept under the page stay in view, without the keyboard.
  const searchVisible = focused && app != null;
  useEffect(() => {
    if (!searchVisible) return;
    // Wait until the input is mounted.
    const frame = requestAnimationFrame(() => inputRef.current?.focus());
    return () => cancelAnimationFrame(frame);
  }, [searchVisible]);

  useEffect(() => {
    const wanted = focus !== "away" ? page : null;
    const was = shownPage.current;
    if (wanted?.kind === was?.kind && wanted?.id === was?.id) return;
    shownPage.current = wanted;
    if (wanted == null) {
      if (was != null) {
        tapeMobileClient.closePage().catch((error) => setSearchError(errorMessage(error)));
      }
      return;
    }
    const show = wanted.kind === "album" ? tapeMobileClient.showAlbum : tapeMobileClient.showArtist;
    show(wanted.id).catch((error) => setPageError(errorMessage(error)));
  }, [focus, page]);

  useEffect(
    () => () => {
      if (shownPage.current != null) {
        void tapeMobileClient.closePage().catch(() => {});
      }
    },
    [],
  );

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
    const subscription = BackHandler.addEventListener("hardwareBackPress", () => {
      closePage();
      return true;
    });
    return () => subscription.remove();
  }, [closePage, focused, page]);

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
            <ActivityIndicator color="#F4F7F5" />
          ) : (
            <Text style={styles.muted}>Open a library to search it.</Text>
          )}
        </View>
      </View>
    );
  }

  return (
    <View style={styles.screen}>
      <UnderPage covered={page != null}>
        <ScreenHeader title="Search" />
        <View style={styles.searchRow}>
        <View style={styles.searchBar}>
          <Svg width={18} height={18} viewBox="0 0 24 24" fill="none">
            <Circle cx={11} cy={11} r={7} stroke="#7E8895" strokeWidth={2} />
            <Path d="M16.5 16.5L21 21" stroke="#7E8895" strokeWidth={2} strokeLinecap="round" />
          </Svg>
          <TextInput
            ref={inputRef}
            value={text}
            onChangeText={changeText}
            placeholder="Artists, albums and tracks"
            placeholderTextColor="#7E8895"
            style={styles.input}
            autoCapitalize="none"
            autoCorrect={false}
            spellCheck={false}
            returnKeyType="search"
            accessibilityLabel="Search the library"
            selectionColor="#4ADE80"
            onFocus={() => setTyping(true)}
            onBlur={() => setTyping(false)}
          />
          {pending ? <ActivityIndicator size="small" color="#7E8895" /> : null}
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
                <Path d="M6 6l12 12M18 6L6 18" stroke="#101214" strokeWidth={3} strokeLinecap="round" />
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
            renderItem={({ item }) => <ResultRow row={item} onPress={activate} />}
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
      </UnderPage>
      {/* The page opens over the results, which keep their scroll for the way back. */}
      {page != null && (
        <OverPage>
          <CatalogPage
            key={`${page.kind}:${page.id}`}
            target={page}
            data={app.library.data}
            currentTrackId={app.player?.trackId ?? null}
            isPlaying={app.player?.status === "playing"}
            error={pageError}
            covered={focus === "covered"}
            backLabel="Search"
            onBack={closePage}
            onPlay={playTrack}
            onPlayAll={playAll}
          />
        </OverPage>
      )}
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

function ResultRow({ row, onPress }: { row: Row; onPress: (row: Row) => void }) {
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
      style={({ pressed }) => [styles.row, pressed && styles.pressed]}
    >
      {row.kind === "artist" ? (
        <View style={[styles.thumb, styles.artistThumb]}>
          <Svg width={18} height={18} viewBox="0 0 24 24" fill="none">
            <Circle cx={12} cy={8} r={4} stroke="#A8B0BA" strokeWidth={2} />
            <Path d="M4 21c0-4 4-6 8-6s8 2 8 6" stroke="#A8B0BA" strokeWidth={2} strokeLinecap="round" />
          </Svg>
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

const styles = StyleSheet.create({
  screen: { flex: 1, backgroundColor: "#101214" },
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
    backgroundColor: "#1E2329",
    borderColor: "#2C3440",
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
  input: { flex: 1, color: "#F4F7F5", fontSize: 16, minHeight: 44, paddingVertical: 8 },
  clearButton: {
    alignItems: "center",
    backgroundColor: "#7E8895",
    borderRadius: 10,
    height: 20,
    justifyContent: "center",
    width: 20,
  },
  banner: { paddingHorizontal: 16, paddingBottom: 8 },
  listContent: { paddingBottom: 24 },
  stale: { opacity: 0.6 },
  sectionTitle: {
    color: "#7E8895",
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
  thumb: { backgroundColor: "#1E2329", borderRadius: 6, height: 40, width: 40 },
  artistThumb: { alignItems: "center", borderRadius: 20, justifyContent: "center" },
  rowText: { flex: 1, minWidth: 0, gap: 2 },
  rowTitle: { color: "#F4F7F5", fontSize: 15 },
  rowDetail: { color: "#7E8895", fontSize: 12 },
  moreText: { color: "#A8B0BA", fontSize: 14, paddingLeft: 52 },
  title: { color: "#F4F7F5", fontSize: 16, fontWeight: "600" },
  muted: { color: "#7E8895", fontSize: 14, textAlign: "center" },
  error: { color: "#F87171", fontSize: 13 },
  pressed: { opacity: 0.6 },
});
