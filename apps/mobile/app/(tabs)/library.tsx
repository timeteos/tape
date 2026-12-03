import { useCallback, useEffect, useEffectEvent, useMemo, useRef, useState, type ComponentRef } from "react";
import { useLocalSearchParams } from "expo-router";
import { Alert, BackHandler, Image, PixelRatio, Pressable, ScrollView, StyleSheet, View } from "react-native";
import { Text } from "@/src/components/Text";

import CatalogPage, { afterCatalogNavigation, useShownPage, type CatalogPageTarget } from "@/src/components/CatalogPage";
import { DownloadsButton } from "@/src/components/Downloads";
import LibraryListing, {
  CatalogLoading,
  GROUPS,
  ListingSortButton,
  useKeptListing,
  type Group,
} from "@/src/components/LibraryListing";
import MusicPicker from "@/src/components/MusicPicker";
import { PageLayers, PageReady } from "@/src/components/PageLayer";
import type { PopupAnchor } from "@/src/components/PopupMenu";
import { ScrollMemory } from "@/src/components/scrollMemory";
import ScreenHeader from "@/src/components/ScreenHeader";
import SharedIcon from "@/src/components/SharedIcon";
import { COVER_RADIUS, GRID_GAP } from "@/src/components/albumGrid";
import {
  canSaveTagEdit,
  confirmDiscardTagEdit,
  planTagEdit,
  RemovalProvider,
  startTagEdit,
  TagEditAdded,
  TagEditHeader,
  TagEditHeading,
  tagEditChanged,
  type TagEdit,
} from "@/src/components/TagEdit";
import { CatalogMenu, menuAt, MoreButton, NewTagMenu, tagSubject, type MenuTarget } from "@/src/components/CatalogMenu";
import { tapeMobileClient } from "@/src/tape/client";
import { useTabFocus, useTabRoot } from "@/src/tape/useTabFocus";
import { plural } from "@/src/tape/format";
import { errorMessage, imageUri, useAppSnapshot } from "@/src/tape/useAppSnapshot";
import type { TrackRowDto } from "@/src/tape/types";
import { fonts, makeStyles, useColors } from "@/src/components/theme";

type Destination = { kind: Group } | { kind: "tag"; id: string };

export default function LibraryScreen() {
  const colors = useColors();
  const styles = useStyles();
  const { browse, tagId, pageKind, pageId, pageTitle, highlightTrackId } = useLocalSearchParams<{
    browse?: string;
    tagId?: string;
    pageKind?: "album" | "artist";
    pageId?: string;
    pageTitle?: string;
    highlightTrackId?: string;
  }>();
  const app = useAppSnapshot();
  const snapshot = app.state?.state === "home" ? app.state.app : null;
  const [destination, setDestination] = useState<Destination | null>(null);
  const [page, setPage] = useState<CatalogPageTarget | null>(null);
  // The album open over an artist's page, for the page it was opened on.
  const [opened, setOpened] = useState<{ on: CatalogPageTarget; album: CatalogPageTarget } | null>(null);
  const album = opened != null && opened.on === page ? opened.album : null;
  // An album or artist opened from the player, over whatever the Library tab currently shows.
  const [directPage, setDirectPage] = useState<CatalogPageTarget | null>(null);
  const [directOpened, setDirectOpened] = useState<{ on: CatalogPageTarget; album: CatalogPageTarget } | null>(null);
  const directAlbum = directOpened != null && directOpened.on === directPage ? directOpened.album : null;
  const [menu, setMenu] = useState<MenuTarget | null>(null);
  const newTagButton = useRef<ComponentRef<typeof Pressable>>(null);
  const [newTagAnchor, setNewTagAnchor] = useState<PopupAnchor | null>(null);
  // The tag being edited on its page, and whether Add music is open over it.
  const [edit, setEdit] = useState<TagEdit | null>(null);
  const [adding, setAdding] = useState(false);
  const [actionError, setActionError] = useState<string | null>(null);
  const [scrollMemory] = useState(() => new ScrollMemory());
  const [gridWidth, setGridWidth] = useState(0);
  const density = PixelRatio.get();
  const tileWidth = Math.max(0, Math.floor((gridWidth - GRID_GAP) * density / 2) / density);
  const runAction = useCallback((action: () => Promise<void>) => {
    setActionError(null);
    action().catch((error) => setActionError(errorMessage(error)));
  }, []);
  const ready = snapshot != null;
  // No Library screen state outlives the library session.
  if (!ready) {
    if (destination != null) setDestination(null);
    if (page != null) setPage(null);
    if (opened != null) setOpened(null);
    if (directPage != null) setDirectPage(null);
    if (directOpened != null) setDirectOpened(null);
    if (menu != null) setMenu(null);
    if (newTagAnchor != null) setNewTagAnchor(null);
    if (edit != null) setEdit(null);
    if (adding) setAdding(false);
    scrollMemory.clear();
  }
  const localOnly = snapshot?.library.localOnly ?? false;
  const catalogVersion = snapshot?.library.version ?? null;
  /** Opens a listing, with `withPage` open over it. */
  const open = useCallback((next: Destination, withPage: CatalogPageTarget | null = null) => {
    setDirectPage(null);
    setPage(withPage);
    setDestination(next);
  }, []);
  const showDestination = useCallback((dest: Destination) => {
    setActionError(null);
    return tapeMobileClient.dispatchLibrary(dest.kind === "tag"
      ? { kind: "showTag", tagId: dest.id }
      : { kind: "showGroup", group: dest.kind });
  }, []);
  // Leaves the tag being edited, asking first if it changed; then `then`.
  const leaveEditThen = useEffectEvent((then: () => void) => {
    const edited = edit == null ? undefined : snapshot?.tags.tags.find((known) => known.id === edit.tagId);
    const leave = () => {
      setEdit(null);
      setAdding(false);
      then();
    };
    if (edit != null && edited != null && tagEditChanged(edit, edited)) confirmDiscardTagEdit(leave);
    else leave();
  });
  const [seenPlayerBrowse, setSeenPlayerBrowse] = useState<string | undefined>(undefined);
  if (
    ready &&
    browse &&
    !tagId &&
    (pageKind === "album" || pageKind === "artist") &&
    typeof pageId === "string" &&
    pageId !== "" &&
    browse !== seenPlayerBrowse
  ) {
    setSeenPlayerBrowse(browse);
    const next: CatalogPageTarget = {
      kind: pageKind,
      id: pageId,
      title: pageTitle ?? "",
      highlightTrackId: highlightTrackId || undefined,
    };
    // If the Library tab is already showing this exact page on top, update it
    // in place (e.g. highlightTrackId) instead of stacking a duplicate over it.
    if (directAlbum != null && directAlbum.kind === next.kind && directAlbum.id === next.id) {
      setDirectOpened((current) => current != null ? { ...current, album: next } : null);
    } else if (directPage != null && directAlbum == null && directPage.kind === next.kind && directPage.id === next.id) {
      setDirectPage(next);
    } else if (directPage == null && album != null && album.kind === next.kind && album.id === next.id) {
      setOpened((current) => current != null ? { ...current, album: next } : null);
    } else if (directPage == null && album == null && page != null && page.kind === next.kind && page.id === next.id) {
      setPage(next);
    } else {
      setDirectPage(next);
    }
  }
  const seenBrowse = useRef<string | undefined>(undefined);
  useEffect(() => {
    // A Home shortcut opens the tag listing; a tag being edited is not left without asking.
    if (!ready || !browse || !tagId || browse === seenBrowse.current) return;
    seenBrowse.current = browse;
    leaveEditThen(() => open({ kind: "tag", id: tagId }));
  }, [ready, browse, tagId, open]);
  const openPage = useCallback((next: CatalogPageTarget) => setPage(next), []);
  const closePage = useCallback(() => setPage(null), []);
  const closeDirectPage = useCallback(() => setDirectPage(null), []);
  const focus = useTabFocus();
  const showListing = useMemo(
    () => destination == null ? undefined : () => showDestination(destination),
    [destination, showDestination],
  );
  const pageCovered = useShownPage(
    ready, focus, directAlbum ?? directPage ?? album ?? page, snapshot?.library,
    (error) => setActionError(errorMessage(error)), showListing,
  );
  const back = useCallback(() => {
    setDestination(null);
    setActionError(null);
  }, []);

  const data = snapshot?.library.data;
  const tags = snapshot?.tags.tags ?? [];
  const tag = destination?.kind === "tag" ? tags.find((tag) => tag.id === destination.id) : undefined;
  const title = destination?.kind === "tag" ? tag?.name ?? "Tag" :
    GROUPS.find((group) => group.kind === destination?.kind)?.label ?? "Library";
  const listingTags = snapshot?.library.listingTags;
  // Wait for the destination's own listing. Home, detail pages and listings
  // for another destination can still be in the snapshot.
  const listing = destination?.kind === "tag"
    ? data?.kind === "track" && listingTags?.length === 1 && listingTags[0] === destination.id
      ? data : null
    : destination && listingTags === null && data?.kind === destination.kind ? data : null;
  const destinationKey = destination?.kind === "tag" ? `tag:${destination.id}` : destination?.kind;
  const view = snapshot?.library;
  const unavailable = destination?.kind === "tag" && ready && !tag;
  // Another tab, or the Add music sheet, can replace the shared catalog while
  // this destination stays open. Keep its list mounted so the native scroll
  // position survives.
  const { kept: savedListing, live: liveListing } = useKeptListing(
    destinationKey, listing, view, ready && !unavailable && actionError == null,
  );

  // The edit of the tag shown; one of a tag left, or gone, is dropped, and
  // Add music with it.
  const editing = edit != null && tag != null && tag.id === edit.tagId ? edit : null;
  if (edit != null && editing == null && ready) setEdit(null);
  if (adding && editing == null) setAdding(false);
  const endEdit = () => {
    setEdit(null);
    setAdding(false);
  };
  // Changes the edit as it is when the change lands (the photo picker
  // answers later), and not one that ended meanwhile.
  const updateEdit = useCallback((update: (current: TagEdit) => TagEdit) => {
    setEdit((current) => current == null ? null : update(current));
  }, []);
  const startEdit = (tagId: string) => {
    const edited = tags.find((known) => known.id === tagId);
    if (edited == null) return;
    if (destination?.kind === "tag" && destination.id === tagId) setPage(null);
    else open({ kind: "tag", id: tagId });
    setEdit(startTagEdit(edited));
  };
  const cancelEdit = () => {
    if (editing == null || tag == null) return;
    if (tagEditChanged(editing, tag)) confirmDiscardTagEdit(endEdit);
    else endEdit();
  };
  const saveEdit = () => {
    if (editing == null || tag == null || !canSaveTagEdit(editing)) return;
    let send: () => Promise<void>;
    try {
      send = planTagEdit(editing, tag);
    } catch (problem) {
      // Nothing was sent: the edit stays, to fix.
      Alert.alert("Tape", errorMessage(problem));
      return;
    }
    endEdit();
    runAction(send);
  };
  // The sheet browsed the catalog: the tag's listing comes back after it.
  const closeAdding = () => {
    setAdding(false);
    if (destination != null) {
      afterCatalogNavigation(() => showDestination(destination)).catch((error) => setActionError(errorMessage(error)));
    }
  };
  const removed = editing?.removed ?? null;
  const removal = useMemo(() => removed == null ? null : {
    removed,
    toggle: (trackId: string) => updateEdit((current) => {
      const next = new Set(current.removed);
      if (!next.delete(trackId)) next.add(trackId);
      return { ...current, removed: next };
    }),
  }, [removed, updateEdit]);
  // While a tag is edited, leaving it asks first whether to drop the edit.
  useTabRoot(() => {
    if (directPage != null) closeDirectPage();
    if (editing != null) return cancelEdit();
    if (page) closePage();
    back();
  });
  const hardwareBack = useRef(() => {});
  useEffect(() => {
    hardwareBack.current = () => {
      // Back closes a player-opened page first, then the listing's pages, then the listing.
      if (directAlbum != null) setDirectOpened(null);
      else if (directPage != null) closeDirectPage();
      else if (album != null) setOpened(null);
      else if (page) closePage();
      else if (editing != null) cancelEdit();
      else back();
    };
  });
  useEffect(() => {
    if (focus !== "here" || (!destination && directPage == null)) return;
    const subscription = BackHandler.addEventListener("hardwareBackPress", () => {
      hardwareBack.current();
      return true;
    });
    return () => subscription.remove();
  }, [focus, destination, directPage]);
  const error = actionError ?? snapshot?.status.lastError ?? app.error;
  const player = snapshot?.player;
  const playTrack = (track: TrackRowDto) => runAction(() => tapeMobileClient.playTrack(track.id));
  const directBackLabel = album?.title || page?.title || title;

  return (
    <View style={styles.screen}>
      <PageLayers
        onBack={closeDirectPage}
        under={
          <PageLayers
            onBack={back}
            swipeBack={editing == null}
            under={
              <>
                <ScreenHeader title="Library" trailing={<DownloadsButton />} />
                {snapshot ? (
                  <ScrollView contentContainerStyle={styles.home}>
                    <View>
                      {GROUPS.map((group) => (
                        <Pressable key={group.kind} accessibilityRole="button"
                          onPress={() => open({ kind: group.kind })}
                          style={({ pressed }) => [styles.row, pressed && styles.pressed]}>
                          {/* The desktop sidebar's icons. */}
                          <SharedIcon name={group.icon} size={20} color={colors.secondary} />
                          <Text style={[styles.rowLabel, styles.rowGrow]}>{group.label}</Text>
                          <SharedIcon name="chevron" size={18} color={colors.faint} />
                        </Pressable>
                      ))}
                    </View>
                    <View style={styles.section}>
                      <Text accessibilityRole="header" style={styles.rowLabel}>Tags</Text>
                      <Pressable
                        ref={newTagButton}
                        accessibilityRole="button"
                        onPress={() =>
                          newTagButton.current?.measureInWindow((x, y, width, height) =>
                            setNewTagAnchor({ x: x + width / 2, y: y + height }),
                          )
                        }
                        style={({ pressed }) => pressed && styles.pressed}
                      >
                        <Text style={styles.text}>New tag</Text>
                      </Pressable>
                    </View>
                    <View style={styles.grid} onLayout={(event) => setGridWidth(event.nativeEvent.layout.width)}>
                      {tileWidth > 0 && tags.map((tag) => {
                        const uri = tag.imageUri ? imageUri(tag.imageUri) : null;
                        return (
                          <Pressable key={tag.id} accessibilityRole="button"
                            accessibilityLabel={tag.name}
                            onPress={() => open({ kind: "tag", id: tag.id })}
                            onLongPress={(event) => setMenu(menuAt(tagSubject(tag), event))}
                            style={({ pressed }) => [{ width: tileWidth }, pressed && styles.pressed]}>
                            <View style={styles.square}>
                              {uri ? <Image source={{ uri }} style={StyleSheet.absoluteFill} /> :
                                <Text style={styles.hash}>#</Text>}
                            </View>
                            <Text numberOfLines={1} style={styles.tileName}>{tag.name}</Text>
                            <Text numberOfLines={1} style={styles.tileDetail}>{plural(tag.files.tracks, "track")}</Text>
                          </Pressable>
                        );
                      })}
                    </View>
                  </ScrollView>
                ) : error ? (
                  <Pressable onPress={app.refresh}><Text accessibilityRole="alert" style={styles.error}>{error}</Text></Pressable>
                ) : <CatalogLoading />}
              </>
            }
          >
            {destination ? (
              <View key={destinationKey} style={styles.routed}>
                {/* The listing slides in once its rows are there. */}
                <PageReady ready={savedListing != null || actionError != null || unavailable} />
                <PageLayers
                  onBack={closePage}
                  under={
                    <>
                      {editing != null ? (
                        <TagEditHeader canSave={canSaveTagEdit(editing)} onCancel={cancelEdit} onSave={saveEdit} />
                      ) : (
                        <ScreenHeader title={title} onBack={back} backLabel="Library"
                          trailing={<><DownloadsButton />{listing && catalogVersion != null && (
                            <ListingSortButton listing={listing} catalogVersion={catalogVersion}
                              localOnly={localOnly} tagged={tag != null} runAction={runAction} />
                          )}
                          {/* A tag's actions, as a long press on its tile. */}
                          {tag ? (
                            <MoreButton label={`${tag.name} actions`} onPress={(event) => setMenu(menuAt(tagSubject(tag), event))} />
                          ) : null}</>}
                        />
                      )}
                      {savedListing ? (
                        <RemovalProvider value={removal}>
                        <LibraryListing
                          key={destinationKey}
                          listing={savedListing.data}
                          catalogVersion={savedListing.view.version}
                          scrollKey={savedListing.scrollKey}
                          localOnly={savedListing.view.localOnly}
                          header={savedListing.view.header}
                          tag={tag}
                          scrollMemory={scrollMemory}
                          covered={!liveListing || page != null || directPage != null || adding || focus !== "here"}
                          currentTrackId={player?.trackId ?? null}
                          onPlay={playTrack}
                          runAction={runAction}
                          onOpen={openPage}
                          onMenu={editing != null ? undefined : setMenu}
                          heading={editing != null && tag != null ? (
                            <TagEditHeading tag={tag} edit={editing} onUpdate={updateEdit} onAddMusic={() => setAdding(true)} />
                          ) : undefined}
                          footer={editing != null ? <TagEditAdded edit={editing} onUpdate={updateEdit} /> : undefined}
                          scrollToTop={editing?.startedAt}
                        />
                        </RemovalProvider>
                      ) : page ? null : actionError || unavailable ? (
                        <View style={styles.centered}>
                          <Text accessibilityRole="alert" style={styles.error}>{actionError ?? "This tag is no longer available."}</Text>
                          {tag || destination.kind !== "tag" ? (
                            <Pressable accessibilityRole="button"
                              onPress={() => void showDestination(destination).catch((error) => setActionError(errorMessage(error)))}>
                              <Text style={styles.text}>Try again</Text>
                            </Pressable>
                          ) : null}
                        </View>
                      ) : <CatalogLoading />}
                      {listing && error && <Text accessibilityRole="alert" style={styles.error}>{error}</Text>}
                    </>
                  }
                >
                  {page ? (
                    <CatalogPage
                      key={`${page.kind}:${page.id}`}
                      target={page}
                      data={data}
                      currentTrackId={player?.trackId ?? null}
                      isPlaying={player?.status === "playing"}
                      error={actionError}
                      covered={pageCovered || directPage != null}
                      backLabel={title}
                      onBack={closePage}
                      album={album}
                      onAlbum={(next) => setOpened(next != null && page != null ? { on: page, album: next } : null)}
                      onOpen={openPage}
                      onPlay={playTrack}
                      onPlayAll={(shuffle) => {
                        if (catalogVersion != null) {
                          runAction(() => tapeMobileClient.playView(catalogVersion, shuffle));
                        }
                      }}
                    />
                  ) : null}
                </PageLayers>
              </View>
            ) : null}
          </PageLayers>
        }
      >
        {directPage ? (
          <CatalogPage
            key={`${directPage.kind}:${directPage.id}`}
            target={directPage}
            data={data}
            currentTrackId={player?.trackId ?? null}
            isPlaying={player?.status === "playing"}
            error={actionError}
            covered={pageCovered}
            backLabel={directBackLabel}
            onBack={closeDirectPage}
            album={directAlbum}
            onAlbum={(next) => setDirectOpened(next != null && directPage != null ? { on: directPage, album: next } : null)}
            onOpen={setDirectPage}
            onPlay={playTrack}
            onPlayAll={(shuffle) => {
              if (catalogVersion != null) {
                runAction(() => tapeMobileClient.playView(catalogVersion, shuffle));
              }
            }}
          />
        ) : null}
      </PageLayers>
      <CatalogMenu target={menu} onOpen={openPage} onEditTag={startEdit} onClose={() => setMenu(null)} />
      {editing != null && tag != null && adding ? (
        <MusicPicker
          tagName={tag.name}
          initial={editing.added}
          onCancel={closeAdding}
          onDone={(added) => {
            updateEdit((current) => ({ ...current, added }));
            closeAdding();
          }}
        />
      ) : null}
      <NewTagMenu
        anchor={newTagAnchor}
        onClose={() => setNewTagAnchor(null)}
        onSubmit={(name) => runAction(() => tapeMobileClient.createTag(name))}
      />
      {!destination && directPage == null && snapshot && error && <Text accessibilityRole="alert" style={styles.error}>{error}</Text>}
    </View>
  );
}

const useStyles = makeStyles((colors) => ({
  screen: { flex: 1, backgroundColor: colors.background },
  centered: {
    flex: 1,
    alignItems: "center",
    justifyContent: "center",
    padding: 24,
  },
  text: { color: colors.text },
  routed: { ...StyleSheet.absoluteFill, backgroundColor: colors.background },
  // No rail here: the same margin on both sides, about 3 mm (19 pt at the
  // ~160 pt per inch of phones).
  home: { paddingHorizontal: 19, paddingBottom: 24, gap: 12 },
  row: { flexDirection: "row", alignItems: "center", gap: 12,
    minHeight: 52, borderBottomWidth: StyleSheet.hairlineWidth, borderColor: colors.line },
  rowLabel: { color: colors.text, fontSize: 18, fontWeight: "600" },
  rowGrow: { flex: 1 },
  // A tag without a picture: the desktop's "#", in its mono font.
  hash: { color: colors.faint, fontFamily: fonts.mono, fontSize: 28 },
  section: { flexDirection: "row", alignItems: "center", justifyContent: "space-between", marginTop: 12 },
  grid: { flexDirection: "row", flexWrap: "wrap", gap: GRID_GAP },
  square: { aspectRatio: 1, borderRadius: COVER_RADIUS, backgroundColor: colors.raised,
    overflow: "hidden", alignItems: "center", justifyContent: "center" },
  tileName: { color: colors.text, fontWeight: "600", marginTop: 5 },
  tileDetail: { color: colors.secondary, marginTop: 2 },
  pressed: { opacity: 0.65 },
  error: { color: colors.error, fontSize: 12, padding: 10 },
}));
