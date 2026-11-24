import { useState, type ReactNode } from "react";
import {
  Image,
  PixelRatio,
  Pressable,
  ScrollView,
  StyleSheet,
  Text,
  useWindowDimensions,
  View,
} from "react-native";

import {
  COVER_RADIUS,
  GRID_COLUMNS,
  GRID_GAP,
  GRID_ROW_GAP,
  SUBTITLE_LINE,
  TITLE_LINE,
  useCoverWidth,
} from "./albumGrid";
import { CollectionBadge, useFileActions, type ActionsTarget } from "./Downloads";
import { SHEET_PADDING, SheetFrame, SheetTitle } from "./Sheet";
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

/** `choice` with `id` added, or removed when it is there: no tag left is all the music. */
function toggled(choice: TagChoice, id: string): TagChoice {
  if (choice == null || choice.length === 0) return [id];
  if (!choice.includes(id)) return [...choice, id];
  const rest = choice.filter((other) => other !== id);
  return rest.length > 0 ? rest : null;
}

/**
 * `choice` as the tags there are now: one whose tags are all gone is all the
 * music, as the core makes it, and not the songs without a tag, which only
 * `[]` is.
 */
function surviving(choice: TagChoice, tags: TagDto[]): TagChoice {
  if (choice == null || choice.length === 0) return choice;
  const kept = choice.filter((id) => tags.some((tag) => tag.id === id));
  return kept.length > 0 ? kept : null;
}

const sameChoice = (a: TagChoice, b: TagChoice) =>
  a == null || b == null ? a === b : a.length === b.length && a.every((id) => b.includes(id));

/** The corner check looks 24 wide, and takes touches 44 wide. */
const CHECK_SIZE = 24;
const CHECK_HIT = 44;

/**
 * The sheet of the Library's title, "Show": the tags as tiles as big as the
 * albums', led by all the music and followed by the songs without a tag and
 * "New tag". As on the desktop, a tap on a tile shows it alone, at once
 * (`onApply`, then the sheet closes), and the check in the corner of a tag's
 * picture adds it to or removes it from the selection, to combine tags, with
 * the sheet staying open over the Library that follows. What was asked for
 * shows and composes at once, before the core answers (`pending`): two checks
 * in a row are both there. A long press on a tag
 * turns the sheet to its actions, and "New tag" to a name: pages of this
 * sheet, since a modal is never opened over a modal. Mount it again (a new
 * `key`) for each opening, so that it starts at its tiles.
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
  /** Asks the core for this selection: false when it refused. */
  onApply: (choice: TagChoice) => Promise<boolean>;
}) {
  // The selection asked for, until the core's is that: the taps that follow
  // start from it, and not from a selection the core has not changed yet.
  const [pending, setPending] = useState<{ choice: TagChoice } | null>(null);
  const [actions, setActions] = useState<ActionsTarget | null>(null);
  const [newTag, setNewTag] = useState(false);
  const closeActions = () => setActions(null);
  const tagActions = useFileActions(actions, closeActions);
  const width = useCoverWidth();
  const screen = useWindowDimensions().width;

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

  const core = currentChoice(tags);
  const asked = pending && surviving(pending.choice, tags.tags);
  if (pending && sameChoice(asked, core)) setPending(null);
  const choice = pending ? asked : core;
  const apply = (next: TagChoice) => {
    setPending({ choice: next });
    void onApply(next).then((accepted) => {
      if (!accepted) setPending(null);
    });
  };
  // A tap shows that choice alone; what is shown already only closes the sheet.
  const show = (next: TagChoice) => {
    if (!sameChoice(next, choice)) apply(next);
    onClose();
  };
  // The grid is as wide as the album grid, which leaves the sheet a little
  // room: centered, on whole pixels, so that the columns still fit when Yoga
  // rounds the edges of the page.
  const grid = GRID_COLUMNS * width + (GRID_COLUMNS - 1) * GRID_GAP;
  const ratio = PixelRatio.get();
  const side = Math.max(0, Math.floor(((screen - 2 * SHEET_PADDING - grid) / 2) * ratio) / ratio);
  return (
    <SheetFrame visible={visible} ownScroll tall onClose={onClose}>
      <SheetTitle>Show</SheetTitle>
      <ScrollView
        keyboardShouldPersistTaps="handled"
        style={styles.scroll}
        contentContainerStyle={[styles.grid, { paddingHorizontal: side }]}
      >
        <Tile
          width={width}
          title="All music"
          detail={plural(tags.libraryFiles.tracks, "song")}
          current={choice == null}
          picture={<SharedIcon name="music" size={32} color={colors.faint} />}
          onPress={() => show(null)}
        />
        {tags.tags.map((tag) => (
          <Tile
            key={tag.id}
            width={width}
            title={tag.name}
            detail={plural(tag.files.tracks, "song")}
            note={tag.autoDownload ? "kept on this phone" : undefined}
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
            current={choice?.includes(tag.id) ?? false}
            picture={<TagPicture tag={tag} />}
            combined={choice?.includes(tag.id) ?? false}
            onPress={() => show([tag.id])}
            onCombine={() => apply(toggled(choice, tag.id))}
            onActions={() => setActions({ scope: tagScope(tag.id), name: tag.name, tag })}
          />
        ))}
        <Tile
          width={width}
          title="Untagged"
          current={choice != null && choice.length === 0}
          picture={<SharedIcon name="tag" size={32} color={colors.faint} />}
          onPress={() => show([])}
        />
        <Tile
          width={width}
          title="New tag"
          action
          picture={<SharedIcon name="plus" size={32} color={colors.accent} />}
          onPress={() => setNewTag(true)}
        />
      </ScrollView>
    </SheetFrame>
  );
}

/**
 * A tile of the grid: a picture as wide as an album's cover, its name under
 * it, then its song count and marks. A tap shows it. A tag's picture has the
 * check (`onCombine`) in its corner, and a long press opens its actions.
 */
function Tile({
  width,
  title,
  detail,
  trailing,
  note,
  picture,
  current = false,
  combined,
  action = false,
  onPress,
  onCombine,
  onActions,
}: {
  width: number;
  title: string;
  /** The song count. */
  detail?: string;
  /** The marks after it: what the phone has of the tag, "Kept". */
  trailing?: ReactNode;
  /** More the screen reader says after the count. */
  note?: string;
  picture: ReactNode;
  /** Whether the Library shows it: it has the accent's outline and name. */
  current?: boolean;
  /** Whether a tag is in the selection, as the corner check says; absent for a tile that cannot be combined. */
  combined?: boolean;
  /** A tile that is not a choice of what to show: its name is in the accent. */
  action?: boolean;
  onPress: () => void;
  onCombine?: () => void;
  /** The long press: the tag's actions. */
  onActions?: () => void;
}) {
  return (
    <View style={{ width }}>
      <Pressable
        accessibilityRole="button"
        accessibilityState={{ selected: current }}
        accessibilityLabel={
          action ? title : ["Show " + title, detail, note].filter(Boolean).join(", ")
        }
        accessibilityHint={onActions ? "Long press for the tag's actions" : undefined}
        accessibilityActions={onActions ? [{ name: "longpress", label: "Tag actions" }] : undefined}
        onAccessibilityAction={(event) => {
          if (event.nativeEvent.actionName === "longpress") onActions?.();
        }}
        onPress={onPress}
        onLongPress={onActions}
        style={({ pressed }) => pressed && styles.pressed}
      >
        <View style={[styles.picture, { width, height: width }]}>
          {picture}
          {current && <View pointerEvents="none" style={styles.outline} />}
        </View>
        <Text
          numberOfLines={1}
          style={[styles.name, (current || action) && styles.nameOn]}
        >
          {title}
        </Text>
        <View style={styles.meta}>
          {detail ? <Text style={styles.count}>{detail}</Text> : null}
          {trailing}
        </View>
      </Pressable>
      {onCombine && (
        <Pressable
          accessibilityRole="checkbox"
          accessibilityLabel={`Combine ${title}`}
          accessibilityState={{ checked: combined }}
          onPress={onCombine}
          style={({ pressed }) => [styles.checkHit, pressed && styles.pressed]}
        >
          <View style={[styles.check, combined && styles.checkOn]}>
            {combined && <SharedIcon name="check" size={14} color={colors.onAccent} />}
          </View>
        </Pressable>
      )}
    </View>
  );
}

/** A tag's picture, or the tag glyph. */
function TagPicture({ tag }: { tag: TagDto }) {
  return tag.imageUri ? (
    <Image
      accessibilityIgnoresInvertColors
      source={{ uri: imageUri(tag.imageUri) }}
      style={styles.image}
    />
  ) : (
    <SharedIcon name="tag" size={32} color={colors.faint} />
  );
}

const styles = StyleSheet.create({
  scroll: { flex: 1 },
  grid: { columnGap: GRID_GAP, flexDirection: "row", flexWrap: "wrap", paddingBottom: 8, rowGap: GRID_ROW_GAP },
  picture: {
    alignItems: "center",
    backgroundColor: colors.surface,
    borderRadius: COVER_RADIUS,
    justifyContent: "center",
    overflow: "hidden",
  },
  image: { height: "100%", width: "100%" },
  outline: {
    ...StyleSheet.absoluteFill,
    borderColor: colors.accent,
    borderRadius: COVER_RADIUS,
    borderWidth: 2.5,
  },
  name: { color: colors.text, fontSize: 14, fontWeight: "500", lineHeight: TITLE_LINE, marginTop: 8 },
  nameOn: { color: colors.accent },
  meta: { alignItems: "center", flexDirection: "row", gap: 6, height: SUBTITLE_LINE, marginTop: 2 },
  count: { color: colors.muted, flexShrink: 1, fontSize: 12, lineHeight: SUBTITLE_LINE },
  kept: { alignItems: "center", flexDirection: "row", gap: 3 },
  keptText: { color: colors.accent, fontSize: 12 },
  // The touch area is bigger than the check, which sits in the picture's corner.
  checkHit: {
    alignItems: "center",
    height: CHECK_HIT,
    justifyContent: "center",
    position: "absolute",
    right: 0,
    top: 0,
    width: CHECK_HIT,
  },
  check: {
    alignItems: "center",
    backgroundColor: "rgba(16, 18, 20, 0.55)",
    borderColor: "rgba(244, 247, 245, 0.9)",
    borderRadius: CHECK_SIZE / 2,
    borderWidth: 1.5,
    height: CHECK_SIZE,
    justifyContent: "center",
    width: CHECK_SIZE,
  },
  checkOn: { backgroundColor: colors.accent, borderColor: colors.accent },
  pressed: { opacity: 0.65 },
});
