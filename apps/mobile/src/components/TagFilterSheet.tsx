import { useState, type ReactNode } from "react";
import { Image, Pressable, ScrollView, StyleSheet, Text, View } from "react-native";

import { CollectionBadge, FileActions, type ActionsTarget } from "./Downloads";
import { SheetFrame, SheetTitle } from "./Sheet";
import SharedIcon from "./SharedIcon";
import { NewTagSheet } from "./TagSheets";
import { colors } from "./theme";
import { tagScope } from "@/src/tape/client";
import { plural } from "@/src/tape/format";
import { imageUri } from "@/src/tape/useAppSnapshot";
import type { TagDto, TagsDto } from "@/src/tape/types";

/**
 * What the Library shows, as the core's tag selection: `null` is all the
 * music, `[]` the songs without a tag, else the songs with all these tags.
 */
export type TagChoice = string[] | null;

/** The selection the core has now. */
export function currentChoice(tags: TagsDto): TagChoice {
  return tags.hasActiveFilter
    ? tags.tags.filter((tag) => tag.selected).map((tag) => tag.id)
    : null;
}

/** `choice` with `id` added, or removed when it is there: no tag left is all the music. */
function toggled(choice: TagChoice, id: string): TagChoice {
  if (choice == null || choice.length === 0) return [id];
  if (!choice.includes(id)) return [...choice, id];
  const rest = choice.filter((other) => other !== id);
  return rest.length > 0 ? rest : null;
}

const sameChoice = (a: TagChoice, b: TagChoice) =>
  a == null || b == null ? a === b : a.length === b.length && a.every((id) => b.includes(id));

/**
 * The sheet of the Library's title, "Show": all the music, the songs without
 * a tag, or the songs with tags to combine. Its checks are a draft: Done
 * applies it with `onApply`, and closing the sheet any other way changes
 * nothing. A long press on a tag opens its actions; "New tag" asks for a
 * name. Mount it again (a new `key`) for each opening, so that the draft
 * starts from the selection then.
 */
export default function TagFilterSheet({
  visible,
  tags,
  onClose,
  onApply,
}: {
  visible: boolean;
  tags: TagsDto;
  onClose: () => void;
  onApply: (choice: TagChoice) => void;
}) {
  const [initial] = useState(() => currentChoice(tags));
  const [draft, setDraft] = useState(initial);
  const [actions, setActions] = useState<ActionsTarget | null>(null);
  const [newTag, setNewTag] = useState(false);
  const done = () => {
    if (!sameChoice(draft, initial)) onApply(draft);
    onClose();
  };
  return (
    <SheetFrame visible={visible} ownScroll onClose={onClose}>
      <SheetTitle>Show</SheetTitle>
      <ScrollView keyboardShouldPersistTaps="handled">
        <ChoiceRow
          checked={draft == null}
          title="All music"
          detail={plural(tags.libraryFiles.tracks, "song")}
          tile={<SharedIcon name="music" size={16} color={colors.secondary} />}
          onPress={() => setDraft(null)}
        />
        {tags.tags.map((tag) => (
          <ChoiceRow
            key={tag.id}
            checked={draft?.includes(tag.id) ?? false}
            title={tag.name}
            detail={plural(tag.files.tracks, "song")}
            tile={<TagTile tag={tag} />}
            trailing={
              <>
                <CollectionBadge files={tag.files} />
                {tag.autoDownload && (
                  <View style={styles.kept}>
                    <SharedIcon name="download" size={11} color={colors.accent} />
                    <Text style={styles.keptText}>Kept</Text>
                  </View>
                )}
              </>
            }
            hint={tag.autoDownload ? "Kept on this phone" : undefined}
            onPress={() => setDraft(toggled(draft, tag.id))}
            onLongPress={() =>
              setActions({ scope: tagScope(tag.id), name: tag.name, tag })
            }
          />
        ))}
        <ChoiceRow
          checked={draft != null && draft.length === 0}
          title="Untagged"
          tile={<SharedIcon name="tag" size={16} color={colors.muted} />}
          onPress={() => setDraft([])}
        />
        <Pressable
          accessibilityRole="button"
          accessibilityLabel="New tag"
          onPress={() => setNewTag(true)}
          style={({ pressed }) => [styles.row, pressed && styles.pressed]}
        >
          <View style={styles.checkSpace} />
          <View style={styles.tile}>
            <SharedIcon name="plus" size={16} color={colors.accent} />
          </View>
          <Text style={styles.newTag}>New tag</Text>
        </Pressable>
      </ScrollView>
      <Pressable
        accessibilityRole="button"
        accessibilityLabel="Done"
        onPress={done}
        style={({ pressed }) => [styles.done, pressed && styles.pressed]}
      >
        <Text style={styles.doneText}>Done</Text>
      </Pressable>
      {/* Inside the sheet: a modal opens over the one it is in. */}
      <FileActions target={actions} onClose={() => setActions(null)} />
      <NewTagSheet visible={newTag} onClose={() => setNewTag(false)} />
    </SheetFrame>
  );
}

function ChoiceRow({
  checked,
  title,
  detail,
  tile,
  trailing,
  hint,
  onPress,
  onLongPress,
}: {
  checked: boolean;
  title: string;
  detail?: string;
  tile: ReactNode;
  trailing?: ReactNode;
  hint?: string;
  onPress: () => void;
  onLongPress?: () => void;
}) {
  return (
    <Pressable
      accessibilityRole="checkbox"
      accessibilityLabel={hint ? `${title}, ${hint}` : title}
      accessibilityState={{ checked }}
      onPress={onPress}
      onLongPress={onLongPress}
      style={({ pressed }) => [styles.row, pressed && styles.pressed]}
    >
      <View style={[styles.check, checked && styles.checkOn]}>
        {checked && <SharedIcon name="check" size={14} color={colors.onAccent} />}
      </View>
      <View style={styles.tile}>{tile}</View>
      <View style={styles.text}>
        <Text numberOfLines={1} style={[styles.name, checked && styles.nameOn]}>
          {title}
        </Text>
        {(detail || trailing) && (
          <View style={styles.meta}>
            {detail ? <Text style={styles.count}>{detail}</Text> : null}
            {trailing}
          </View>
        )}
      </View>
    </Pressable>
  );
}

/** A tag's picture, or the tag glyph. */
function TagTile({ tag }: { tag: TagDto }) {
  return tag.imageUri ? (
    <Image source={{ uri: imageUri(tag.imageUri) }} style={styles.image} />
  ) : (
    <SharedIcon name="tag" size={16} color={colors.secondary} />
  );
}

const styles = StyleSheet.create({
  row: { alignItems: "center", flexDirection: "row", gap: 12, minHeight: 56 },
  check: {
    alignItems: "center",
    borderColor: colors.faint,
    borderRadius: 13,
    borderWidth: 1.5,
    height: 26,
    justifyContent: "center",
    width: 26,
  },
  checkSpace: { width: 26 },
  checkOn: { backgroundColor: colors.accent, borderColor: colors.accent },
  tile: {
    alignItems: "center",
    backgroundColor: colors.surface,
    borderRadius: 8,
    height: 36,
    justifyContent: "center",
    overflow: "hidden",
    width: 36,
  },
  image: { height: "100%", width: "100%" },
  text: { flex: 1, minWidth: 0 },
  name: { color: colors.text, fontSize: 15, fontWeight: "500" },
  nameOn: { color: colors.accent },
  meta: { alignItems: "center", flexDirection: "row", gap: 6, marginTop: 2 },
  count: { color: colors.muted, fontSize: 12 },
  kept: { alignItems: "center", flexDirection: "row", gap: 3 },
  keptText: { color: colors.accent, fontSize: 12 },
  newTag: { color: colors.accent, fontSize: 15, fontWeight: "500" },
  done: {
    alignItems: "center",
    backgroundColor: colors.accent,
    borderRadius: 22,
    height: 44,
    justifyContent: "center",
    marginTop: 8,
  },
  doneText: { color: colors.onAccent, fontSize: 15, fontWeight: "600" },
  pressed: { opacity: 0.65 },
});
