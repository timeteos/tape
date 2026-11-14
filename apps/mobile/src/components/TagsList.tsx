import { useRef } from "react";
import { FlatList, Pressable, StyleSheet, Text, View } from "react-native";
import SharedIcon from "./SharedIcon";
import { CollectionBadge } from "./Downloads";
import { colors } from "./theme";
import { plural } from "@/src/tape/format";
import type { TagDto } from "@/src/tape/types";

/** Tag names open a catalog; the adjacent selection buttons keep this tab open. */
export default function TagsList({
  tags,
  onSelect,
  onLongPress,
  onOpenCatalog,
}: {
  tags: TagDto[];
  onSelect: (ids: string[] | null) => Promise<void>;
  onLongPress: (tag: TagDto) => void;
  onOpenCatalog: () => void;
}) {
  const selected = tags.filter((t) => t.selected).map((t) => t.id);
  // The last ids sent, until the call returns: a second tap made before the
  // snapshot arrives adds to them, not to the stale selection.
  const sent = useRef<string[] | null>(null);
  const select = (ids: string[], close: boolean) => {
    sent.current = ids;
    // No selected tags means the whole catalog, as on desktop.
    onSelect(ids.length ? ids : null)
      .then(
        () => {
          if (close) onOpenCatalog();
        },
        () => {},
      )
      .then(() => {
        if (sent.current === ids) sent.current = null;
      });
  };
  return (
    <View style={styles.catalog}>
      <View style={styles.heading}>
        <Text numberOfLines={1} style={styles.hint}>
          {selected.length > 1
            ? `Songs with all ${selected.length} tags`
            : selected.length
              ? "Songs with this tag"
              : "Tap a name to browse it, + to combine tags"}
        </Text>
      </View>
      <FlatList
        data={tags}
        keyExtractor={(tag) => tag.id}
        contentContainerStyle={styles.list}
        ListEmptyComponent={<Text style={styles.empty}>No tags yet.</Text>}
        renderItem={({ item: tag }) => {
          const checked = tag.selected;
          return (
            <View style={[styles.row, checked && styles.rowOn]}>
              <Pressable
                accessibilityRole="button"
                accessibilityLabel={`Open ${tag.name}`}
                onPress={() => select([tag.id], true)}
                onLongPress={() => onLongPress(tag)}
                style={({ pressed }) => [
                  styles.nameButton,
                  pressed && styles.pressed,
                ]}
              >
                <View style={[styles.glyph, checked && styles.glyphOn]}>
                  <SharedIcon
                    name="tag"
                    size={16}
                    color={checked ? colors.accent : colors.secondary}
                  />
                </View>
                <View style={styles.text}>
                  <Text
                    numberOfLines={1}
                    style={[styles.name, checked && styles.selected]}
                  >
                    {tag.name}
                  </Text>
                  <View style={styles.meta}>
                    <Text style={styles.count}>
                      {plural(tag.files.tracks, "song")}
                    </Text>
                    <CollectionBadge files={tag.files} />
                  </View>
                </View>
              </Pressable>
              <Pressable
                accessibilityRole="checkbox"
                accessibilityState={{ checked }}
                accessibilityLabel={`${checked ? "Remove" : "Add"} ${tag.name} ${checked ? "from" : "to"} selection`}
                onPress={() =>
                  select(
                    checked
                      ? (sent.current ?? selected).filter((id) => id !== tag.id)
                      : [...(sent.current ?? selected), tag.id],
                    false,
                  )
                }
                style={({ pressed }) => [
                  styles.iconButton,
                  pressed && styles.pressed,
                ]}
              >
                <View style={[styles.selection, checked && styles.selectionOn]}>
                  <SharedIcon
                    name={checked ? "check" : "plus"}
                    size={14}
                    color={checked ? colors.onAccent : colors.secondary}
                  />
                </View>
              </Pressable>
            </View>
          );
        }}
      />
    </View>
  );
}
const styles = StyleSheet.create({
  catalog: { flex: 1, backgroundColor: colors.background },
  heading: {
    flexDirection: "row",
    alignItems: "center",
    minHeight: 44,
    paddingLeft: 16,
    paddingRight: 4,
  },
  hint: { color: colors.muted, fontSize: 12, flex: 1 },
  iconButton: {
    width: 56,
    minHeight: 60,
    justifyContent: "center",
    alignItems: "center",
  },
  list: { paddingBottom: 20 },
  row: { flexDirection: "row", alignItems: "center" },
  rowOn: { backgroundColor: colors.accentTint },
  nameButton: {
    flex: 1,
    minHeight: 60,
    flexDirection: "row",
    alignItems: "center",
    paddingLeft: 16,
    gap: 14,
  },
  glyph: {
    width: 36,
    height: 36,
    borderRadius: 8,
    backgroundColor: colors.surface,
    alignItems: "center",
    justifyContent: "center",
  },
  glyphOn: { backgroundColor: colors.background },
  text: { flex: 1, minWidth: 0 },
  name: { color: colors.text, fontSize: 15, fontWeight: "500" },
  selected: { color: colors.accent },
  meta: { flexDirection: "row", alignItems: "center", gap: 6, marginTop: 2 },
  count: { color: colors.muted, fontSize: 12 },
  selection: {
    width: 26,
    height: 26,
    borderRadius: 13,
    borderWidth: 1.5,
    borderColor: colors.faint,
    alignItems: "center",
    justifyContent: "center",
  },
  selectionOn: { backgroundColor: colors.accent, borderColor: colors.accent },
  empty: { color: colors.secondary, padding: 18 },
  pressed: { opacity: 0.65 },
});
