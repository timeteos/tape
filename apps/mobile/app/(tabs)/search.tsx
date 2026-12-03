import React, { useCallback, useEffect, useEffectEvent, useRef, useState } from "react";
import { ActivityIndicator, BackHandler, Keyboard, Pressable, View } from "react-native";
import { FlashList } from "@shopify/flash-list";
import { Text, TextInput } from "@/src/components/Text";

import { CatalogMenu, type MenuTarget } from "@/src/components/CatalogMenu";
import CatalogPage, { useShownPage, type CatalogPageTarget } from "@/src/components/CatalogPage";
import SharedIcon from "@/src/components/SharedIcon";
import { PageLayers } from "@/src/components/PageLayer";
import ScreenHeader from "@/src/components/ScreenHeader";
import SearchResultRow from "@/src/components/SearchResultRow";
import { tapeMobileClient } from "@/src/tape/client";
import { useTabFocus, useTabRoot } from "@/src/tape/useTabFocus";
import type { SearchDto, SearchResultDto, TrackRowDto } from "@/src/tape/types";
import { errorMessage, useAppSnapshot } from "@/src/tape/useAppSnapshot";
import { makeStyles, useColors } from "@/src/components/theme";

const EMPTY_SEARCH: SearchDto = { query: "", results: [], history: [] };

export default function SearchScreen() {
  const colors = useColors();
  const styles = useStyles();
  const snapshot = useAppSnapshot();
  const app = snapshot.state?.state === "home" ? snapshot.state.app : null;

  const [text, setText] = useState("");
  const [typing, setTyping] = useState(false);
  const [searchError, setSearchError] = useState<string | null>(null);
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
  const showingHistory = text === "";
  const pending = !showingHistory && answer.query !== text;
  const results = showingHistory ? answer.history : answer.results;
  const hasResults = results.length > 0;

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

  // The Add music sheet searches the same palette: back on this tab, its
  // answer is to this tab's text again.
  const resync = useEffectEvent(() => {
    if (started.current && answer.query !== text) search(text);
  });
  useEffect(() => {
    if (focused) resync();
  }, [focused]);

  const changeText = (next: string) => {
    setText(next);
    search(next);
  };

  const clearHistory = () => {
    tapeMobileClient.clearSearchHistory().catch((error) => setSearchError(errorMessage(error)));
  };

  // --- Album and artist pages ---------------------------------------------
  // Search results have their own view. Closing a detail page restores the
  // catalog's underlying view, which can be Home or a library listing.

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
  const pageCovered = useShownPage(
    app != null, focus, album ?? page, app?.library, (error) => setPageError(errorMessage(error)),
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
    // Back closes the album over an artist's page first, then the page.
    const subscription = BackHandler.addEventListener("hardwareBackPress", () => {
      if (album != null) setOpened(null);
      else closePage();
      return true;
    });
    return () => subscription.remove();
  }, [closePage, focused, page, album]);

  const activate = (item: SearchResultDto) => {
    tapeMobileClient
      .recordSearchHistory(item.kind, item.id)
      .catch((error) => setSearchError(errorMessage(error)));
    switch (item.kind) {
      case "artist":
        openPage({ kind: "artist", id: item.id, title: item.name });
        break;
      case "album":
        openPage({ kind: "album", id: item.id, title: item.title });
        break;
      case "track":
        // Every track opens its album, including the unknown-album group.
        openPage(
          { kind: "album", id: item.albumId, title: item.title, highlightTrackId: item.id },
        );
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
              <SharedIcon name="search" size={18} color={colors.muted} />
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
                  <SharedIcon name="close" size={11} color={colors.background} />
                </Pressable>
              ) : null}
            </View>
            {/* The keyboard hides the tab bar and the player: this gives them back. */}
            {typing ? (
              <Pressable
                accessibilityRole="button"
                accessibilityLabel="Hide the keyboard"
                hitSlop={6}
                onPress={() => Keyboard.dismiss()}
                style={({ pressed }) => [styles.dismissButton, pressed && styles.dismissButtonPressed]}
              >
                <SharedIcon name="close" size={18} color={colors.text} />
              </Pressable>
            ) : null}
            </View>

            {shownError != null ? (
              <Text accessibilityRole="alert" style={[styles.error, styles.banner]}>{shownError}</Text>
            ) : null}

            {hasResults ? (
              <FlashList
                data={results}
                keyExtractor={rowKey}
                getItemType={(item) => item.kind}
                keyboardShouldPersistTaps="handled"
                keyboardDismissMode="on-drag"
                contentContainerStyle={styles.listContent}
                style={pending ? styles.stale : null}
                ListHeaderComponent={
                  showingHistory ? (
                    <View style={styles.historyHeader}>
                      <Text style={styles.historyTitle}>Recent</Text>
                      <Pressable
                        accessibilityRole="button"
                        accessibilityLabel="Clear recent searches"
                        hitSlop={8}
                        onPress={clearHistory}
                        style={({ pressed }) => pressed && styles.pressed}
                      >
                        <Text style={styles.historyClear}>Clear</Text>
                      </Pressable>
                    </View>
                  ) : undefined
                }
                renderItem={({ item }) => <SearchResultRow item={item} onPress={activate} onMenu={setMenu} />}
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
            covered={pageCovered}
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

function rowKey(item: SearchResultDto) {
  return `${item.kind}:${item.id}`;
}

const useStyles = makeStyles((colors) => ({
  screen: { flex: 1, backgroundColor: colors.background },
  centered: { flex: 1, alignItems: "center", justifyContent: "center", gap: 12, padding: 24 },
  searchRow: {
    alignItems: "center",
    flexDirection: "row",
    gap: 10,
    marginBottom: 12,
    paddingHorizontal: 16,
  },
  searchBar: {
    alignItems: "center",
    backgroundColor: colors.raised,
    borderColor: colors.line,
    borderRadius: 22,
    borderWidth: 1,
    flex: 1,
    flexDirection: "row",
    gap: 8,
    minHeight: 44,
    paddingHorizontal: 14,
  },
  dismissButton: {
    alignItems: "center",
    backgroundColor: colors.raised,
    borderColor: colors.line,
    borderRadius: 22,
    borderWidth: 1,
    height: 44,
    justifyContent: "center",
    width: 44,
  },
  dismissButtonPressed: { backgroundColor: colors.active },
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
  historyHeader: {
    alignItems: "center",
    flexDirection: "row",
    justifyContent: "space-between",
    paddingBottom: 6,
    paddingHorizontal: 16,
    paddingTop: 4,
  },
  historyTitle: { color: colors.text, fontSize: 18, fontWeight: "700" },
  historyClear: { color: colors.accent, fontSize: 15, fontWeight: "500" },
  stale: { opacity: 0.6 },
  title: { color: colors.text, fontSize: 16, fontWeight: "600" },
  muted: { color: colors.muted, fontSize: 14, textAlign: "center" },
  error: { color: colors.error, fontSize: 13 },
  pressed: { opacity: 0.6 },
}));
