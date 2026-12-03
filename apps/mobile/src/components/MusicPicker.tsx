import { useCallback, useEffect, useMemo, useRef, useState, type RefObject } from "react";
import { ActivityIndicator, Keyboard, Modal, Platform, Pressable, StyleSheet, View } from "react-native";
import { FlashList } from "@shopify/flash-list";
import { GestureHandlerRootView } from "react-native-gesture-handler";
import { useSafeAreaInsets } from "react-native-safe-area-context";

import CatalogPage from "./CatalogPage";
import LibraryListing, { CatalogLoading, GROUPS, ListingSortButton, useKeptListing } from "./LibraryListing";
import {
  CancelButton,
  PickDoneButton,
  PickingProvider,
  pickState,
  picksSummary,
  togglePick,
  usePicking,
  type PickItem,
  type Picks,
} from "./pick";
import ScreenHeader, { GUTTER, HEADER_HEIGHT } from "./ScreenHeader";
import { ScrollMemory } from "./scrollMemory";
import SearchResultRow, { resultPick } from "./SearchResultRow";
import SharedIcon from "./SharedIcon";
import { Text, TextInput } from "./Text";
import { makeStyles, useColors } from "./theme";

import { NO_TARGET, routeTarget } from "@/src/navigation/catalog";
import PageStack, { usePageCovered, usePageReady } from "@/src/navigation/PageStack";
import {
  GROUP_LABELS,
  routeTitle,
  type CatalogPageTarget,
  type Entry,
  type Group,
  type Route,
} from "@/src/navigation/routes";
import { setCatalogOverride } from "@/src/navigation/store";
import { closeEntry, pushEntry, top } from "@/src/navigation/stacks";
import { tapeMobileClient } from "@/src/tape/client";
import type { SearchResultDto } from "@/src/tape/types";
import { errorMessage, useApp, useAppSnapshot } from "@/src/tape/useAppSnapshot";

/**
 * Add music, over a tag being edited: the Library's Tracks, Albums and
 * Artists, their pages and a search, where a ⊕ on each row marks it for the
 * tag. ✓ hands the marks back (`onDone`); ✕ drops what was marked here.
 *
 * It browses the shared catalog, as a tab does: whoever opened it shows its
 * own view again once it is closed.
 */
export default function MusicPicker({
  tagName,
  initial,
  onCancel,
  onDone,
}: {
  tagName: string;
  /** What the edit already adds. */
  initial: Picks;
  onCancel: () => void;
  onDone: (picks: Picks) => void;
}) {
  const insets = useSafeAreaInsets();
  const styles = useStyles();
  const [picks, setPicks] = useState(initial);
  const toggle = useCallback((item: PickItem) => {
    // Marked with its album or its artist: it cannot be unmarked by itself.
    setPicks((current) => pickState(current, item) === "within" ? current : togglePick(current, item));
  }, []);
  const done = useCallback(() => onDone(picks), [onDone, picks]);
  const picking = useMemo(() => ({ picks, toggle, onDone: done }), [picks, toggle, done]);
  // Android's Back goes back a page of the sheet, and from its root closes it.
  const backRef = useRef(onCancel);
  return (
    <Modal
      visible
      animationType="slide"
      // iOS's card, which a swipe down dismisses (`onRequestClose`); a full screen elsewhere.
      presentationStyle={Platform.OS === "ios" ? "pageSheet" : "fullScreen"}
      onRequestClose={Platform.OS === "android" ? () => backRef.current() : onCancel}
    >
      <GestureHandlerRootView style={[styles.sheet, { paddingTop: Platform.OS === "ios" ? 8 : insets.top }]}>
        <PickingProvider value={picking}>
          <Browser tagName={tagName} onCancel={onCancel} backRef={backRef} />
        </PickingProvider>
        {picks.size > 0 ? (
          <View pointerEvents="none" style={[styles.summary, { bottom: 16 + insets.bottom }]}>
            <Text style={styles.summaryText}>{picksSummary(picks)}</Text>
          </View>
        ) : null}
      </GestureHandlerRootView>
    </Modal>
  );
}

/** The owner of the catalog override while the sheet is open. */
const OVERRIDE_OWNER = "music-picker";

/**
 * The sheet's pages, in a stack of its own: the root (the groups, or the
 * search results), a group's listing over it, and an album's or an artist's
 * page over that (or over the results). The catalog shows the page on top:
 * the sheet decides it while it is open, and whoever opened it gets its own
 * view back once it is closed (ADR 0016).
 */
function Browser({
  tagName,
  onCancel,
  backRef,
}: {
  tagName: string;
  onCancel: () => void;
  /** Set to what the system's Back does here. */
  backRef: RefObject<() => void>;
}) {
  const snapshot = useAppSnapshot();
  const ready = snapshot.state?.state === "home";
  const [pages, setPages] = useState<{ entries: Entry[]; next: number }>({ entries: [], next: 0 });
  const { entries } = pages;
  const openRoute = useCallback((route: Route) => {
    Keyboard.dismiss();
    setPages((current) => {
      const next = pushEntry(current.entries, route, `p${current.next}`);
      return { entries: next, next: next.length > current.entries.length ? current.next + 1 : current.next };
    });
  }, []);
  const closePage = useCallback((key: string) => {
    setPages((current) => ({ ...current, entries: closeEntry(current.entries, key) }));
  }, []);

  const last = top(entries);
  const target = useMemo(() => (last == null ? NO_TARGET : routeTarget(last.route)), [last]);
  useEffect(() => {
    setCatalogOverride(OVERRIDE_OWNER, target);
  }, [target]);
  useEffect(() => () => setCatalogOverride(OVERRIDE_OWNER, null), []);

  useEffect(() => {
    backRef.current = () => {
      if (last != null) closePage(last.key);
      else onCancel();
    };
  });

  const items = entries.map((entry, at) => {
    const below = at > 0 ? entries[at - 1] : null;
    const backLabel = below != null ? routeTitle(below.route) : "Add music";
    const onBack = () => closePage(entry.key);
    const { route } = entry;
    return {
      key: entry.key,
      node: route.kind === "listing" ? (
        <PickerListing group={route.group} backLabel={backLabel} onBack={onBack} onOpen={openRoute} />
      ) : route.kind === "tag" ? null : (
        <CatalogPage
          target={route}
          backLabel={backLabel}
          onBack={onBack}
          onOpen={openRoute}
          onGone={onBack}
          artistId={route.kind === "album" && below?.route.kind === "artist" ? below.route.id : undefined}
        />
      ),
    };
  });

  return (
    <PageStack
      root={
        <Root
          tagName={tagName}
          ready={ready}
          onCancel={onCancel}
          onGroup={(group) => openRoute({ kind: "listing", group })}
          onOpen={openRoute}
        />
      }
      items={items}
      onBack={closePage}
    />
  );
}

/** A group's listing in the sheet: a row's ⊕ marks it for the tag. */
function PickerListing({
  group,
  backLabel,
  onBack,
  onOpen,
}: {
  group: Group;
  backLabel: string;
  onBack: () => void;
  onOpen: (page: CatalogPageTarget) => void;
}) {
  const styles = useStyles();
  const app = useApp();
  const covered = usePageCovered();
  const [scrollMemory] = useState(() => new ScrollMemory());
  const [error, setError] = useState<string | null>(null);
  const runAction = useCallback((action: () => Promise<void>) => {
    setError(null);
    action().catch((failure) => setError(errorMessage(failure)));
  }, []);
  const library = app?.library;
  const data = library?.data;
  const listing = library?.listingTags === null && data?.kind === group ? data : null;
  const { kept, live } = useKeptListing(group, listing, library, app != null && error == null);
  usePageReady(kept != null || error != null);
  return (
    <View style={styles.routed}>
      <ScreenHeader
        title={GROUP_LABELS[group]}
        onBack={onBack}
        backLabel={backLabel}
        trailing={
          <>
            {kept != null ? (
              <ListingSortButton
                listing={kept.data}
                catalogVersion={kept.view.version}
                localOnly={kept.view.localOnly}
                tagged={false}
                disabled={!live}
                runAction={runAction}
              />
            ) : null}
            <PickDoneButton />
          </>
        }
      />
      {kept != null ? (
        <LibraryListing
          key={group}
          listing={kept.data}
          catalogVersion={kept.view.version}
          scrollKey={kept.scrollKey}
          localOnly={kept.view.localOnly}
          header={kept.view.header}
          scrollMemory={scrollMemory}
          covered={!live || covered}
          currentTrackId={null}
          onPlay={() => {}}
          runAction={runAction}
          onOpen={onOpen}
        />
      ) : error != null ? (
        <Text accessibilityRole="alert" style={styles.error}>{error}</Text>
      ) : <CatalogLoading />}
    </View>
  );
}

/** The sheet's first page: its title, a search, and the groups or the search's results. */
function Root({
  tagName,
  ready,
  onCancel,
  onGroup,
  onOpen,
}: {
  tagName: string;
  ready: boolean;
  onCancel: () => void;
  onGroup: (group: Group) => void;
  onOpen: (page: CatalogPageTarget) => void;
}) {
  const colors = useColors();
  const styles = useStyles();
  const snapshot = useAppSnapshot();
  const app = snapshot.state?.state === "home" ? snapshot.state.app : null;
  const picking = usePicking();
  const [text, setText] = useState("");
  const [searchError, setSearchError] = useState<string | null>(null);
  const answer = app?.search;
  const searching = text.trim() !== "";
  const pending = searching && answer?.query !== text;
  const results = searching && answer?.query === text ? answer.results : [];

  const changeText = (next: string) => {
    setText(next);
    setSearchError(null);
    if (next.trim() !== "") {
      tapeMobileClient.search(next).catch((failure) => setSearchError(errorMessage(failure)));
    }
  };
  // Leaving the root with the keyboard up: it goes with it.
  useEffect(() => () => Keyboard.dismiss(), []);

  const activate = (item: SearchResultDto) => {
    switch (item.kind) {
      case "artist":
        onOpen({ kind: "artist", id: item.id, title: item.name });
        break;
      case "album":
        onOpen({ kind: "album", id: item.id, title: item.title });
        break;
      case "track":
        // A track is marked where it is found.
        picking?.toggle(resultPick(item));
        break;
    }
  };

  return (
    <View style={styles.root}>
      <View style={styles.header}>
        <CancelButton label="Cancel adding" onPress={onCancel} />
        <Text accessibilityRole="header" numberOfLines={1} style={styles.title}>Add to “{tagName}”</Text>
        <PickDoneButton />
      </View>
      <View style={styles.searchBar}>
        <SharedIcon name="search" size={18} color={colors.muted} />
        <TextInput
          value={text}
          onChangeText={changeText}
          placeholder="Search your library"
          placeholderTextColor={colors.muted}
          style={styles.input}
          autoCapitalize="none"
          autoCorrect={false}
          spellCheck={false}
          returnKeyType="search"
          accessibilityLabel="Search the library"
          selectionColor={colors.accent}
        />
        {pending ? <ActivityIndicator size="small" color={colors.muted} /> : null}
        {text !== "" ? (
          <Pressable
            accessibilityRole="button"
            accessibilityLabel="Clear search"
            hitSlop={10}
            onPress={() => changeText("")}
            style={styles.clearButton}
          >
            <SharedIcon name="close" size={11} color={colors.background} />
          </Pressable>
        ) : null}
      </View>
      {searchError != null ? <Text accessibilityRole="alert" style={styles.error}>{searchError}</Text> : null}
      {!ready ? (
        <CatalogLoading />
      ) : searching ? (
        results.length > 0 ? (
          <FlashList
            data={results}
            keyExtractor={(item) => `${item.kind}:${item.id}`}
            getItemType={(item) => item.kind}
            keyboardShouldPersistTaps="handled"
            keyboardDismissMode="on-drag"
            contentContainerStyle={styles.listContent}
            renderItem={({ item }) => <SearchResultRow item={item} onPress={activate} />}
          />
        ) : pending ? null : (
          <Text style={styles.empty}>No results for “{text}”</Text>
        )
      ) : (
        <View style={styles.groups}>
          {GROUPS.map((group) => (
            <Pressable
              key={group.kind}
              accessibilityRole="button"
              onPress={() => onGroup(group.kind)}
              style={({ pressed }) => [styles.groupRow, pressed && styles.pressed]}
            >
              <SharedIcon name={group.icon} size={20} color={colors.secondary} />
              <Text style={styles.groupLabel}>{group.label}</Text>
              <SharedIcon name="chevron" size={18} color={colors.faint} />
            </Pressable>
          ))}
        </View>
      )}
    </View>
  );
}

const useStyles = makeStyles((colors) => ({
  sheet: { backgroundColor: colors.background, flex: 1 },
  routed: { ...StyleSheet.absoluteFill, backgroundColor: colors.background },
  root: { flex: 1 },
  header: {
    alignItems: "center",
    flexDirection: "row",
    gap: 8,
    height: HEADER_HEIGHT,
    paddingHorizontal: GUTTER - 4,
  },
  title: { color: colors.text, flex: 1, fontSize: 16, fontWeight: "600", textAlign: "center" },
  searchBar: {
    alignItems: "center",
    backgroundColor: colors.raised,
    borderColor: colors.line,
    borderRadius: 22,
    borderWidth: 1,
    flexDirection: "row",
    gap: 8,
    marginBottom: 8,
    marginHorizontal: GUTTER,
    minHeight: 44,
    paddingHorizontal: 14,
  },
  input: { color: colors.text, flex: 1, fontSize: 16, minHeight: 44, paddingVertical: 8 },
  clearButton: {
    alignItems: "center",
    backgroundColor: colors.muted,
    borderRadius: 10,
    height: 20,
    justifyContent: "center",
    width: 20,
  },
  groups: { paddingHorizontal: 19 },
  groupRow: {
    alignItems: "center",
    borderBottomWidth: StyleSheet.hairlineWidth,
    borderColor: colors.line,
    flexDirection: "row",
    gap: 12,
    minHeight: 52,
  },
  groupLabel: { color: colors.text, flex: 1, fontSize: 18, fontWeight: "600" },
  listContent: { paddingBottom: 96 },
  empty: { color: colors.muted, fontSize: 14, padding: 24, textAlign: "center" },
  error: { color: colors.error, fontSize: 13, paddingHorizontal: GUTTER, paddingVertical: 8 },
  summary: {
    alignSelf: "center",
    backgroundColor: colors.active,
    borderRadius: 999,
    paddingHorizontal: 14,
    paddingVertical: 8,
    position: "absolute",
  },
  summaryText: { color: colors.text, fontSize: 13, fontWeight: "600" },
  pressed: { opacity: 0.65 },
}));
