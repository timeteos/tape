import { useState, type ReactNode } from "react";
import { Image, Pressable, ScrollView, StyleSheet, Text, View } from "react-native";

import { CollectionBadge, useFileActions, type ActionsTarget } from "./Downloads";
import { SheetFrame, SheetTitle } from "./Sheet";
import SharedIcon from "./SharedIcon";
import { TextEntryView } from "./TagSheets";
import { colors } from "./theme";
import { tagScope, tapeMobileClient } from "@/src/tape/client";
import { plural } from "@/src/tape/format";
import { MAX_TAG_NAME_CHARS, showFailure } from "@/src/tape/tags";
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

/**
 * `choice` as the tags that are there now: a tag deleted since it was checked
 * (here or by a sync) is dropped, and a choice left with none of its tags is
 * all the music, not the songs without a tag, which only `[]` chose.
 */
function pruned(choice: TagChoice, tags: TagDto[]): TagChoice {
  if (choice == null || choice.length === 0) return choice;
  const kept = choice.filter((id) => tags.some((tag) => tag.id === id));
  return kept.length > 0 ? kept : null;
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
 * nothing. A long press on a tag turns the sheet to its actions, and "New
 * tag" to a name: pages of this sheet, since a modal is never opened over a
 * modal. Mount it again (a new `key`) for each opening, so that the draft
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
  const [draft, setDraft] = useState(() => currentChoice(tags));
  const [actions, setActions] = useState<ActionsTarget | null>(null);
  const [newTag, setNewTag] = useState(false);
  const closeActions = () => setActions(null);
  const tagActions = useFileActions(actions, closeActions);

  // What the checks show and Done applies: the draft over the tags there are now.
  const choice = pruned(draft, tags.tags);
  const done = () => {
    if (!sameChoice(choice, currentChoice(tags))) onApply(choice);
    onClose();
  };

  if (actions != null) {
    return (
      <SheetFrame
        visible={visible}
        ownScroll={tagActions.ownScroll}
        onClose={closeActions}
        onBack={tagActions.onBack ?? closeActions}
      >
        {tagActions.content}
      </SheetFrame>
    );
  }
  if (newTag) {
    const back = () => setNewTag(false);
    return (
      <SheetFrame visible={visible} onClose={back}>
        <TextEntryView
          title="New tag"
          placeholder="Tag name"
          submitLabel="Create"
          maxLength={MAX_TAG_NAME_CHARS}
          onBack={back}
          onSubmit={(name) => {
            tapeMobileClient.createTag(name).catch(showFailure);
            back();
          }}
        />
      </SheetFrame>
    );
  }
  return (
    <SheetFrame visible={visible} ownScroll onClose={onClose}>
      <SheetTitle>Show</SheetTitle>
      <ScrollView keyboardShouldPersistTaps="handled">
        <ChoiceRow
          role="radio"
          checked={choice == null}
          title="All music"
          detail={plural(tags.libraryFiles.tracks, "song")}
          tile={<SharedIcon name="music" size={16} color={colors.secondary} />}
          onPress={() => setDraft(null)}
        />
        {tags.tags.map((tag) => (
          <ChoiceRow
            key={tag.id}
            role="checkbox"
            checked={choice?.includes(tag.id) ?? false}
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
            note={tag.autoDownload ? "kept on this phone" : undefined}
            onPress={() => setDraft(toggled(choice, tag.id))}
            onActions={() => setActions({ scope: tagScope(tag.id), name: tag.name, tag })}
          />
        ))}
        <ChoiceRow
          role="radio"
          checked={choice != null && choice.length === 0}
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
    </SheetFrame>
  );
}

function ChoiceRow({
  role,
  checked,
  title,
  detail,
  tile,
  trailing,
  note,
  onPress,
  onActions,
}: {
  /** A radio: one choice that excludes the tags. A checkbox: a tag to combine. */
  role: "radio" | "checkbox";
  checked: boolean;
  title: string;
  detail?: string;
  tile: ReactNode;
  trailing?: ReactNode;
  /** More the screen reader says after the count. */
  note?: string;
  onPress: () => void;
  /** The long press: the tag's actions. */
  onActions?: () => void;
}) {
  return (
    <Pressable
      accessibilityRole={role}
      accessibilityLabel={[title, detail, note].filter(Boolean).join(", ")}
      accessibilityState={{ checked }}
      accessibilityHint={onActions ? "Long press for the tag's actions" : undefined}
      accessibilityActions={onActions ? [{ name: "longpress", label: "Tag actions" }] : undefined}
      onAccessibilityAction={(event) => {
        if (event.nativeEvent.actionName === "longpress") onActions?.();
      }}
      onPress={onPress}
      onLongPress={onActions}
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
