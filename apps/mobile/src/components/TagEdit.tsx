import { errorAlert } from "@/src/components/BugReport";
import { createContext, useContext, useRef, useState } from "react";
import { Alert, Image, Platform, Pressable, useWindowDimensions, View } from "react-native";
import * as ImagePicker from "expo-image-picker";

import { CancelButton, DoneButton, pickKey, picksSummary, type PickItem, type Picks } from "./pick";
import { Item, PopupMenu, type PopupAnchor } from "./PopupMenu";
import { HEADER_HEIGHT, GUTTER } from "./ScreenHeader";
import SharedIcon from "./SharedIcon";
import { Text, TextInput } from "./Text";
import { makeStyles, useColors } from "./theme";

import { tapeMobileClient } from "@/src/tape/client";
import {
  MAX_TAG_DESCRIPTION_CHARS,
  MAX_TAG_NAME_CHARS,
  normalizeTagDescription,
  normalizeTagName,
  tagTextProblem,
} from "@/src/tape/tags";
import type { TagDto } from "@/src/tape/types";
import { artworkUri } from "@/src/tape/artwork";
import { errorMessage } from "@/src/tape/useAppSnapshot";

/** The picture's share of the screen's width while the tag is edited. */
const EDIT_PICTURE_SHARE = 0.42;
/** The cover of a track, album or artist to add, in dp. */
const ADDED_ART_SIZE = 44;

/**
 * A tag being edited on its page: Edit in its menu makes its picture, name
 * and description fields, and its tracks removable; Add music marks more to
 * add. Nothing changes until ✓, which sends it all; ✕ drops it.
 */
export type TagEdit = {
  tagId: string;
  /** When Edit was chosen: the tag's list goes to its top. */
  startedAt: number;
  name: string;
  description: string;
  /** The picture: as it is, or one chosen or generated (a file URI). */
  picture: { kind: "keep" } | { kind: "set"; uri: string };
  /** The tracks to take out of the tag. */
  removed: ReadonlySet<string>;
  /** What to add to it. */
  added: Picks;
};

export function startTagEdit(tag: TagDto): TagEdit {
  return {
    tagId: tag.id,
    startedAt: Date.now(),
    name: tag.name,
    description: tag.description ?? "",
    picture: { kind: "keep" },
    removed: new Set(),
    added: new Map(),
  };
}

/** Why the edit cannot be saved yet, `null` when it can. */
function editProblems(edit: TagEdit) {
  return {
    name: tagTextProblem(edit.name, MAX_TAG_NAME_CHARS, normalizeTagName, false),
    description: tagTextProblem(edit.description, MAX_TAG_DESCRIPTION_CHARS, normalizeTagDescription, true),
  };
}

export function canSaveTagEdit(edit: TagEdit) {
  const problems = editProblems(edit);
  return problems.name == null && problems.description == null;
}

/** Whether ✕ would drop anything. */
export function tagEditChanged(edit: TagEdit, tag: TagDto) {
  return normalizeTagName(edit.name) !== tag.name
    || normalizeTagDescription(edit.description) !== (tag.description ?? "")
    || edit.picture.kind !== "keep"
    || edit.removed.size > 0
    || edit.added.size > 0;
}

/**
 * The commands of the edit, made before any is sent (it throws if one
 * cannot be: a picture that is not a file), to send in order: the texts, the
 * picture, what goes out, then what comes in (an added album brings back a
 * track of it that was taken out).
 */
export function planTagEdit(edit: TagEdit, tag: TagDto): () => Promise<void> {
  const id = tag.id;
  const steps: (() => Promise<void>)[] = [];
  const name = normalizeTagName(edit.name);
  const description = normalizeTagDescription(edit.description);
  if (name !== tag.name) steps.push(() => tapeMobileClient.renameTag(id, name));
  if (description !== (tag.description ?? "")) {
    steps.push(() => tapeMobileClient.setTagDescription(id, description === "" ? null : description));
  }
  if (edit.picture.kind === "set") {
    const path = fileUriPath(edit.picture.uri);
    steps.push(() => tapeMobileClient.setTagImage(id, path));
  }
  const removed = [...edit.removed];
  if (removed.length > 0) steps.push(() => tapeMobileClient.removeTracksFromTag(id, removed));
  const added = [...edit.added.values()];
  const ids = (kind: PickItem["kind"]) => added.filter((item) => item.kind === kind).map((item) => item.id);
  const [artists, albums, tracks] = [ids("artist"), ids("album"), ids("track")];
  if (artists.length > 0) steps.push(() => tapeMobileClient.addArtistsToTag(id, artists));
  if (albums.length > 0) steps.push(() => tapeMobileClient.addAlbumsToTag(id, albums));
  if (tracks.length > 0) steps.push(() => tapeMobileClient.addTracksToTag(id, tracks));
  return async () => {
    for (const step of steps) await step();
  };
}

/**
 * The path of a `file://` URI (`file:///…` or `file://localhost/…`, without
 * its query or fragment), as the core reads files. The system's picker gives
 * a copy in the app's cache: anything else is refused.
 */
export function fileUriPath(uri: string): string {
  const match = /^file:\/\/(?:localhost)?(\/[^?#]*)/.exec(uri);
  if (match == null) throw new Error("The chosen picture is not a file on this phone.");
  try {
    return decodeURIComponent(match[1]);
  } catch {
    // A "%" that encodes nothing is the path's own.
    return match[1];
  }
}

/** Asks whether to drop the changes; `onDiscard` on yes. */
export function confirmDiscardTagEdit(onDiscard: () => void) {
  Alert.alert("Discard your changes to this tag?", undefined, [
    { text: "Keep Editing", style: "cancel" },
    { text: "Discard Changes", style: "destructive", onPress: onDiscard },
  ]);
}

/**
 * The system's choice of a picture: the photo library, then its own square
 * crop. `null` when nothing was chosen.
 */
async function choosePicture(): Promise<string | null> {
  const result = await ImagePicker.launchImageLibraryAsync({
    mediaTypes: ["images"],
    allowsEditing: true,
    aspect: [1, 1],
    quality: 0.9,
  });
  return result.canceled ? null : (result.assets[0]?.uri ?? null);
}

/** A new generated picture: the file URI of a PNG. */
async function generatePicture(): Promise<string> {
  const path = await tapeMobileClient.generatePicture();
  return "file://" + path.split("/").map(encodeURIComponent).join("/");
}

/** The header of a tag being edited: ✕ drops the edit, ✓ saves it. */
export function TagEditHeader({ canSave, onCancel, onSave }: { canSave: boolean; onCancel: () => void; onSave: () => void }) {
  const styles = useStyles();
  return (
    <View style={styles.header}>
      <CancelButton label="Cancel editing" onPress={onCancel} />
      <Text accessibilityRole="header" style={styles.headerTitle}>Edit tag</Text>
      <DoneButton label="Save the tag" disabled={!canSave} onPress={onSave} />
    </View>
  );
}

/**
 * The tag's heading while it is edited, in place of its picture, its
 * description and its Play bar: the picture (a tap changes it), the name and
 * the description as fields, and Add music.
 */
export function TagEditHeading({
  tag,
  edit,
  onUpdate,
  onAddMusic,
}: {
  tag: TagDto;
  edit: TagEdit;
  /** Changes the edit as it is then, if it is still going. */
  onUpdate: (update: (edit: TagEdit) => TagEdit) => void;
  onAddMusic: () => void;
}) {
  const colors = useColors();
  const styles = useStyles();
  const { width } = useWindowDimensions();
  // Smaller than the tag's picture: the fields stay above the keyboard.
  const size = Math.round(width * EDIT_PICTURE_SHARE);
  const problems = editProblems(edit);
  // A name left empty is told once the field is left, not while it is typed.
  const [nameLeft, setNameLeft] = useState(false);
  const shownNameProblem = problems.name != null && (nameLeft || problems.name.startsWith("Too long")) ? problems.name : null;
  const uri = edit.picture.kind === "set" ? edit.picture.uri : artworkUri(tag.artwork, size);
  // The menu of the picture, where it was tapped.
  const [menu, setMenu] = useState<PopupAnchor | null>(null);
  // What a choice does once the menu is gone: the photo picker cannot show
  // over it on iOS, where the menu is gone once its modal is dismissed.
  const after = useRef<(() => void) | null>(null);
  const runAfter = () => {
    after.current?.();
    after.current = null;
  };
  const setPicture = (pick: () => Promise<string | null>) => {
    // A picture ready after this edit was dropped is not for the next one.
    const startedAt = edit.startedAt;
    pick().then(
      (chosen) => {
        if (chosen != null) onUpdate((current) =>
          current.startedAt === startedAt ? { ...current, picture: { kind: "set", uri: chosen } } : current);
      },
      (error) => errorAlert("Tape", errorMessage(error)),
    );
  };
  const choose = (pick: () => Promise<string | null>) => {
    after.current = () => setPicture(pick);
    setMenu(null);
  };
  return (
    // Only its fields and buttons take touches: a swipe elsewhere scrolls the list under it.
    <View pointerEvents="box-none" style={styles.heading}>
      <PopupMenu
        anchor={menu}
        onClose={() => setMenu(null)}
        onGone={Platform.OS !== "ios" ? runAfter : undefined}
        onDismiss={Platform.OS === "ios" ? runAfter : undefined}
      >
        <Item icon={<SharedIcon name="folderOpen" size={18} />} text="Choose photo" onPress={() => choose(choosePicture)} />
        <Item icon={<SharedIcon name="shuffle" size={18} />} text="New random picture" onPress={() => choose(generatePicture)} />
      </PopupMenu>
      <Pressable
        accessibilityRole="button"
        accessibilityLabel="Change the picture"
        onPress={(event) => {
          // A choice still waiting for the last menu to go is dropped.
          after.current = null;
          setMenu({ x: event.nativeEvent.pageX, y: event.nativeEvent.pageY });
        }}
        style={({ pressed }) => [styles.picture, { width: size, height: size }, pressed && styles.pressed]}
      >
        {uri != null ? (
          <Image accessibilityIgnoresInvertColors source={{ uri }} style={styles.pictureImage} />
        ) : (
          <Text style={styles.hash}>#</Text>
        )}
        <View style={styles.pictureBadge}>
          <Text style={styles.pictureBadgeText}>Edit</Text>
        </View>
      </Pressable>
      <TextInput
        accessibilityLabel="Tag name"
        placeholder="Tag name"
        placeholderTextColor={colors.faint}
        selectionColor={colors.accent}
        returnKeyType="done"
        value={edit.name}
        onChangeText={(name) => onUpdate((current) => ({ ...current, name }))}
        onBlur={() => setNameLeft(true)}
        style={[styles.field, styles.name]}
      />
      {shownNameProblem != null ? <Text accessibilityRole="alert" style={styles.problem}>{shownNameProblem}</Text> : null}
      <TextInput
        accessibilityLabel="Description"
        multiline
        placeholder="Add a description"
        placeholderTextColor={colors.faint}
        selectionColor={colors.accent}
        value={edit.description}
        onChangeText={(description) => onUpdate((current) => ({ ...current, description }))}
        style={[styles.field, styles.description]}
      />
      {problems.description != null ? <Text accessibilityRole="alert" style={styles.problem}>{problems.description}</Text> : null}
      <Pressable
        accessibilityRole="button"
        onPress={onAddMusic}
        style={({ pressed }) => [styles.addMusic, pressed && styles.pressed]}
      >
        <View style={styles.addIcon}>
          <SharedIcon name="plus" size={14} color={colors.onAccent} />
        </View>
        <Text style={styles.addMusicText}>Add music</Text>
        {edit.added.size > 0 ? <Text numberOfLines={1} style={styles.addedCount}>{picksSummary(edit.added)}</Text> : null}
      </Pressable>
    </View>
  );
}

/** What the edit adds, under the tag's tracks: each can be dropped again. */
export function TagEditAdded({
  edit,
  onUpdate,
}: {
  edit: TagEdit;
  onUpdate: (update: (edit: TagEdit) => TagEdit) => void;
}) {
  const styles = useStyles();
  const colors = useColors();
  if (edit.added.size === 0) return null;
  return (
    <View style={styles.added}>
      <Text accessibilityRole="header" style={styles.addedTitle}>To add</Text>
      {[...edit.added.values()].map((item) => {
        const uri = artworkUri(item.artwork, ADDED_ART_SIZE);
        return (
        <View key={pickKey(item.kind, item.id)} style={styles.addedRow}>
          <RemoveButton
            label={`Do not add ${item.title || "Unknown"}`}
            removed={false}
            onPress={() => onUpdate((current) => {
              const added = new Map(current.added);
              added.delete(pickKey(item.kind, item.id));
              return { ...current, added };
            })}
          />
          <View style={[styles.addedArt, item.kind === "artist" && styles.addedArtist]}>
            {uri ? (
              <Image source={{ uri }} style={styles.pictureImage} />
            ) : (
              <SharedIcon name={item.kind === "artist" ? "person" : "waveform"} size={18} color={colors.faint} />
            )}
          </View>
          <View style={styles.addedText}>
            <Text numberOfLines={1} style={styles.addedName}>{item.title || "Unknown"}</Text>
            <Text numberOfLines={1} style={styles.addedDetail}>{item.subtitle}</Text>
          </View>
        </View>
        );
      })}
    </View>
  );
}

/** The tracks of an edited tag that are to go, and how a row marks one. */
type Removal = { removed: ReadonlySet<string>; toggle: (trackId: string) => void };

const RemovalContext = createContext<Removal | null>(null);

export const RemovalProvider = RemovalContext.Provider;

/** The removal under way, `null` unless the tag is being edited. */
export function useRemoval(): Removal | null {
  return useContext(RemovalContext);
}

/** The red ⊖ that marks a track to go; once marked, a ↺ that keeps it. */
export function RemoveButton({ label, removed, onPress }: { label: string; removed: boolean; onPress: () => void }) {
  const colors = useColors();
  const styles = useStyles();
  return (
    <Pressable
      accessibilityRole="button"
      accessibilityLabel={label}
      hitSlop={10}
      onPress={onPress}
      style={({ pressed }) => [styles.remove, removed && styles.restore, pressed && styles.pressed]}
    >
      {removed ? <SharedIcon name="plus" size={12} color={colors.text} /> : <View style={styles.minus} />}
    </Pressable>
  );
}

const useStyles = makeStyles((colors) => ({
  header: {
    alignItems: "center",
    flexDirection: "row",
    gap: 8,
    height: HEADER_HEIGHT,
    paddingHorizontal: GUTTER - 4,
  },
  headerTitle: { color: colors.muted, flex: 1, fontSize: 15, fontWeight: "600", textAlign: "center" },
  heading: { alignItems: "center", gap: 10, paddingBottom: 4, paddingHorizontal: GUTTER, paddingTop: 8 },
  picture: {
    alignItems: "center",
    backgroundColor: colors.raised,
    borderRadius: 10,
    justifyContent: "center",
    overflow: "hidden",
  },
  pictureImage: { height: "100%", width: "100%" },
  hash: { color: colors.faint, fontSize: 44 },
  pictureBadge: {
    alignItems: "center",
    backgroundColor: "rgba(0, 0, 0, 0.55)",
    bottom: 0,
    height: 36,
    justifyContent: "center",
    left: 0,
    position: "absolute",
    right: 0,
  },
  pictureBadgeText: { color: "#FFFFFF", fontSize: 13, fontWeight: "600" },
  field: {
    alignSelf: "stretch",
    backgroundColor: colors.raised,
    borderRadius: 10,
    color: colors.text,
    paddingHorizontal: 12,
  },
  name: { fontSize: 17, fontWeight: "600", minHeight: 46, textAlign: "center" },
  description: { fontSize: 14, lineHeight: 19, minHeight: 72, paddingTop: 10, paddingBottom: 10, textAlignVertical: "top" },
  problem: { alignSelf: "stretch", color: colors.error, fontSize: 12 },
  addMusic: { alignItems: "center", alignSelf: "stretch", flexDirection: "row", gap: 12, minHeight: 48 },
  addIcon: {
    alignItems: "center",
    backgroundColor: colors.accent,
    borderRadius: 11,
    height: 22,
    justifyContent: "center",
    width: 22,
  },
  addMusicText: { color: colors.accent, fontSize: 15, fontWeight: "600" },
  addedCount: { color: colors.muted, flex: 1, fontSize: 13, textAlign: "right" },
  added: { paddingBottom: 24, paddingTop: 8 },
  addedTitle: { color: colors.muted, fontSize: 13, fontWeight: "600", paddingBottom: 4, paddingHorizontal: GUTTER, paddingTop: 12 },
  addedRow: { alignItems: "center", flexDirection: "row", gap: 12, minHeight: 60, paddingHorizontal: GUTTER },
  addedArt: {
    alignItems: "center",
    backgroundColor: colors.surface,
    borderRadius: 6,
    height: ADDED_ART_SIZE,
    justifyContent: "center",
    overflow: "hidden",
    width: ADDED_ART_SIZE,
  },
  addedArtist: { borderRadius: 22 },
  addedText: { flex: 1, minWidth: 0 },
  addedName: { color: colors.text, fontSize: 15, fontWeight: "500" },
  addedDetail: { color: colors.muted, fontSize: 12, marginTop: 2 },
  remove: {
    alignItems: "center",
    backgroundColor: colors.error,
    borderRadius: 11,
    height: 22,
    justifyContent: "center",
    width: 22,
  },
  restore: { backgroundColor: colors.raised, borderColor: colors.lineStrong, borderWidth: 1 },
  minus: { backgroundColor: "#FFFFFF", borderRadius: 1, height: 2, width: 10 },
  pressed: { opacity: 0.65 },
}));
