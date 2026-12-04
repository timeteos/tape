import { useCallback, useRef, useState, type ComponentRef } from "react";
import { Image, PixelRatio, Pressable, ScrollView, StyleSheet, View } from "react-native";
import { Text } from "@/src/components/Text";

import { DownloadsButton } from "@/src/components/Downloads";
import { CatalogLoading, GROUPS } from "@/src/components/LibraryListing";
import type { PopupAnchor } from "@/src/components/PopupMenu";
import ScreenHeader from "@/src/components/ScreenHeader";
import SharedIcon from "@/src/components/SharedIcon";
import { COVER_RADIUS, GRID_GAP } from "@/src/components/albumGrid";
import { CatalogMenu, menuAt, NewTagMenu, tagSubject, type MenuTarget } from "@/src/components/CatalogMenu";
import { openEditingTag, opener } from "@/src/navigation/navigation";
import TabStack from "@/src/navigation/TabStack";
import { tapeMobileClient } from "@/src/tape/client";
import { plural } from "@/src/tape/format";
import { errorMessage, imageUri, useAppSnapshot } from "@/src/tape/useAppSnapshot";
import { fonts, makeStyles, useColors } from "@/src/components/theme";

const open = opener("library");

export default function LibraryScreen() {
  const colors = useColors();
  const styles = useStyles();
  const app = useAppSnapshot();
  const snapshot = app.state?.state === "home" ? app.state.app : null;
  const [menu, setMenu] = useState<MenuTarget | null>(null);
  const newTagButton = useRef<ComponentRef<typeof Pressable>>(null);
  const [newTagAnchor, setNewTagAnchor] = useState<PopupAnchor | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);
  const [gridWidth, setGridWidth] = useState(0);
  const density = PixelRatio.get();
  const tileWidth = Math.max(0, Math.floor((gridWidth - GRID_GAP) * density / 2) / density);
  const runAction = useCallback((action: () => Promise<void>) => {
    setActionError(null);
    action().catch((error) => setActionError(errorMessage(error)));
  }, []);
  // No Library screen state outlives the library session.
  if (snapshot == null) {
    if (menu != null) setMenu(null);
    if (newTagAnchor != null) setNewTagAnchor(null);
  }
  const tags = snapshot?.tags.tags ?? [];
  const error = actionError ?? snapshot?.status.lastError ?? app.error;

  const root = (
    <View style={styles.screen}>
      <ScreenHeader title="Library" trailing={<DownloadsButton />} />
      {snapshot ? (
        <ScrollView contentContainerStyle={styles.home}>
          <View>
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
                  onPress={() => open({ kind: "tag", id: tag.id }, tag.name)}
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
      <CatalogMenu
        target={menu}
        onOpen={open}
        // A tile's Edit opens the tag's page, already editing.
        onEditTag={(tagId) => {
          const tag = tags.find((known) => known.id === tagId);
          if (tag != null) openEditingTag("library", tag.id, tag.name);
        }}
        onClose={() => setMenu(null)}
      />
      <NewTagMenu
        anchor={newTagAnchor}
        onClose={() => setNewTagAnchor(null)}
        onSubmit={(name) => runAction(() => tapeMobileClient.createTag(name))}
      />
      {snapshot && error && <Text accessibilityRole="alert" style={styles.error}>{error}</Text>}
    </View>
  );
  // Listings, tags, albums and artists open over the menu, which keeps its scroll.
  return <TabStack tab="library" root={root} />;
}

const useStyles = makeStyles((colors) => ({
  screen: { flex: 1, backgroundColor: colors.background },
  text: { color: colors.text },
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
