import { ErrorMessage, ReportButton } from "@/src/components/BugReport";
import { useCallback, useRef, useState, type ComponentRef } from "react";
import { Image, PixelRatio, Pressable, StyleSheet, View } from "react-native";
import { useSharedValue } from "react-native-reanimated";
import CatalogViewport, { type CatalogViewportHandle } from "@/src/components/CatalogViewport";
import { ScrollMemory } from "@/src/components/scrollMemory";
import { Text } from "@/src/components/Text";

import { CollectionBadge, DownloadsButton } from "@/src/components/Downloads";
import { CatalogLoading, GROUPS } from "@/src/components/LibraryListing";
import type { PopupAnchor } from "@/src/components/PopupMenu";
import ScreenHeader from "@/src/components/ScreenHeader";
import TopFade from "@/src/components/TopFade";
import SharedIcon from "@/src/components/SharedIcon";
import { CAPTION_HEIGHT, COVER_RADIUS, GRID_COLUMNS, GRID_GAP, SUBTITLE_LINE, TITLE_LINE } from "@/src/components/albumGrid";
import { CatalogMenu, menuAt, NewTagMenu, tagSubject, type MenuTarget } from "@/src/components/CatalogMenu";
import { openEditingTag, opener } from "@/src/navigation/navigation";
import TabStack from "@/src/navigation/TabStack";
import { tapeMobileClient } from "@/src/tape/client";
import { plural } from "@/src/tape/format";
import { artworkUri } from "@/src/tape/artwork";
import { errorMessage, refresh, useSnapshotError, useSnapshotValue } from "@/src/tape/useAppSnapshot";
import { fonts, makeStyles, useColors } from "@/src/components/theme";

const open = opener("library");
const HOME_GUTTER = 19;

export default function LibraryScreen() {
  const colors = useColors();
  const styles = useStyles();
  const counts = useSnapshotValue(s => s?.state === "home" && s.app.remote.device
    ? s.app.tags.reportedDevice === s.app.remote.device ? s.app.tags.reported : null
    : undefined);
  const tags = useSnapshotValue(state => state?.state === "home" ? state.app.tags.tags : null);
  const readError = useSnapshotError();
  const [menu, setMenu] = useState<MenuTarget | null>(null);
  const newTagButton = useRef<ComponentRef<typeof Pressable>>(null);
  const [newTagAnchor, setNewTagAnchor] = useState<PopupAnchor | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);
  const [width, setWidth] = useState(0);
  const density = PixelRatio.get();
  const tileWidth = Math.max(0, Math.floor((width - 2 * HOME_GUTTER - GRID_GAP) * density / GRID_COLUMNS) / density);
  const scrollY = useSharedValue(0);
  const [scrollMemory] = useState(() => new ScrollMemory());
  const list = useRef<CatalogViewportHandle>(null);
  const runAction = useCallback((action: () => Promise<void>) => {
    setActionError(null);
    action().catch((error) => setActionError(errorMessage(error)));
  }, []);
  // No Library screen state outlives the library session.
  if (tags == null) {
    if (menu != null) setMenu(null);
    if (newTagAnchor != null) setNewTagAnchor(null);
  }
  const error = actionError ?? readError;

  const root = (
    <View style={styles.screen} onLayout={(event) => setWidth(event.nativeEvent.layout.width)}>
      <ScreenHeader title="Library" trailing={<DownloadsButton />} />
      {tags ? (
        <View style={styles.list}>
          <CatalogViewport
            ref={list}
            total={tags.length}
            window={{ visibleStart: 0, rows: tags }}
            columns={GRID_COLUMNS}
            rowHeight={tileWidth + CAPTION_HEIGHT + GRID_GAP}
            scrollKey="library-tags"
            scrollMemory={scrollMemory}
            scrollY={scrollY}
            bottomPadding={24}
            lineStyle={styles.line}
            header={<View style={styles.home}>
              {GROUPS.map((group) => (
                <Pressable key={group.kind} accessibilityRole="button"
                  onPress={() => open({ kind: "listing", group: group.kind }, group.label)}
                  style={({ pressed }) => [styles.row, pressed && styles.pressed]}>
                  {/* The desktop sidebar's icons. */}
                  <SharedIcon name={group.icon} size={20} color={colors.secondary} />
                  <Text style={[styles.rowLabel, styles.rowGrow]}>{group.label}</Text>
                  <SharedIcon name="chevron" size={18} color={colors.faint} />
                </Pressable>
              ))}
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
            </View>}
            renderRow={(tag) => {
              if (tag === undefined) return <View style={{ width: tileWidth }} />;
              const uri = artworkUri(tag.artwork, tileWidth);
              return (
                <Pressable accessibilityRole="button"
                  accessibilityLabel={tag.name}
                  onPress={() => open({ kind: "tag", id: tag.id }, tag.name)}
                  onLongPress={(event) => setMenu(menuAt(tagSubject(tag), event))}
                  style={({ pressed }) => [{ width: tileWidth }, pressed && styles.pressed]}>
                  <View style={styles.square}>
                    {uri ? <Image source={{ uri }} style={StyleSheet.absoluteFill} /> :
                      <Text style={styles.hash}>#</Text>}
                  </View>
                  <Text numberOfLines={1} style={styles.tileName}>{tag.name}</Text>
                  <View style={styles.tagFacts}>
                    <Text numberOfLines={1} style={styles.tileDetail}>{plural(tag.files.tracks, "track")}</Text>
                    <CollectionBadge files={tag.files} count={counts === undefined ? tag.files.local : counts?.[tag.id] ?? 0} />
                  </View>
                </Pressable>
              );
            }}
          />
          <TopFade offset={scrollY} />
        </View>
      ) : error ? (
        <>
          <Pressable onPress={refresh}><Text accessibilityRole="alert" style={styles.error}>{error}</Text></Pressable>
          <ReportButton title="Library error" detail={error} />
        </>
      ) : <CatalogLoading />}
      <CatalogMenu
        target={menu}
        onOpen={open}
        // A tile's Edit opens the tag's page, already editing.
        onEditTag={(tagId) => {
          const tag = tags?.find((known) => known.id === tagId);
          if (tag != null) openEditingTag("library", tag.id, tag.name);
        }}
        onClose={() => setMenu(null)}
      />
      <NewTagMenu
        anchor={newTagAnchor}
        onClose={() => setNewTagAnchor(null)}
        onSubmit={(name) => runAction(() => tapeMobileClient.createTag(name))}
      />
      {tags && error && <ErrorMessage title="Library error" detail={error} style={styles.error} />}
    </View>
  );
  // Listings, tags, albums and artists open over the menu, which keeps its scroll.
  return <TabStack tab="library" root={root} onRootTop={() => list.current?.showTop()} />;
}

const useStyles = makeStyles((colors) => ({
  screen: { flex: 1, backgroundColor: colors.background },
  list: { flex: 1 },
  text: { color: colors.text },
  home: { paddingHorizontal: HOME_GUTTER, paddingBottom: 12 },
  line: { paddingHorizontal: HOME_GUTTER, justifyContent: "space-between" },
  row: { flexDirection: "row", alignItems: "center", gap: 12,
    minHeight: 52, borderBottomWidth: StyleSheet.hairlineWidth, borderColor: colors.line },
  rowLabel: { color: colors.text, fontSize: 18, fontWeight: "600" },
  rowGrow: { flex: 1 },
  // A tag without a picture: the desktop's "#", in its mono font.
  hash: { color: colors.faint, fontFamily: fonts.mono, fontSize: 28 },
  section: { flexDirection: "row", alignItems: "center", justifyContent: "space-between", marginTop: 12 },
  square: { aspectRatio: 1, borderRadius: COVER_RADIUS, backgroundColor: colors.raised,
    overflow: "hidden", alignItems: "center", justifyContent: "center" },
  tileName: { color: colors.text, fontWeight: "600", marginTop: 8, lineHeight: TITLE_LINE },
  tagFacts: { flexDirection: "row", alignItems: "center", gap: 5 },
  tileDetail: { color: colors.secondary, marginTop: 2, lineHeight: SUBTITLE_LINE },
  pressed: { opacity: 0.65 },
  error: { color: colors.error, fontSize: 12, padding: 10 },
}));
