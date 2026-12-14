import { createContext, useContext } from "react";
import { Pressable, View } from "react-native";

import { GUTTER } from "./ScreenHeader";
import SharedIcon from "./SharedIcon";
import { Text } from "./Text";
import { makeStyles, useColors } from "./theme";
import type { ArtworkDto } from "@/src/tape/types";

/**
 * Picking music to add to a tag: the Library's lists and pages, shown in the
 * Add music sheet, give each row a button that marks it (⊕, then ✓) in place
 * of opening its menu or acting on its file. Outside the sheet there is no
 * picking, and the rows are as everywhere else.
 */

export type PickKind = "track" | "album" | "artist";

/** Something that can be marked, and what a list of marks shows of it. */
export type PickItem = {
  kind: PickKind;
  id: string;
  title: string;
  subtitle: string;
  artwork: ArtworkDto | null;
  /** The album and the artists it is part of: marking one of them marks it too. */
  albumId?: string | null;
  artistIds?: readonly string[];
};

/** The marks, by `pickKey`. */
export type Picks = ReadonlyMap<string, PickItem>;

export const pickKey = (kind: PickKind, id: string) => `${kind}:${id}`;

/** Whether `item` is marked: by itself, or `within` an album or an artist that is. */
export type PickState = "off" | "on" | "within";

export function pickState(picks: Picks, item: PickItem): PickState {
  if (picks.has(pickKey(item.kind, item.id))) return "on";
  if (item.albumId != null && picks.has(pickKey("album", item.albumId))) return "within";
  if (item.artistIds?.some((id) => picks.has(pickKey("artist", id)))) return "within";
  return "off";
}

/** `picks` with `item` marked, or no longer marked. */
export function togglePick(picks: Picks, item: PickItem): Picks {
  const key = pickKey(item.kind, item.id);
  const next = new Map(picks);
  if (next.has(key)) next.delete(key);
  else next.set(key, item);
  return next;
}

type Picking = {
  picks: Picks;
  toggle: (item: PickItem) => void;
  /** Ends the picking, keeping the marks: the ✓ of the sheet's headers. */
  onDone: () => void;
};

const PickingContext = createContext<Picking | null>(null);

export const PickingProvider = PickingContext.Provider;

/** The picking under way, `null` outside the Add music sheet. */
export function usePicking(): Picking | null {
  return useContext(PickingContext);
}

/** The round ⊕ that marks `item`, ✓ once marked; an item marked within its album or artist is shown so, and cannot be unmarked by itself. */
export function PickButton({ item, onMedia = false }: { item: PickItem; onMedia?: boolean }) {
  const picking = usePicking();
  const colors = useColors();
  const styles = useStyles();
  if (picking == null) return null;
  const state = pickState(picking.picks, item);
  const on = state !== "off";
  return (
    <Pressable
      accessibilityRole="checkbox"
      accessibilityLabel={`Add ${item.title || "Unknown"}`}
      accessibilityState={{ checked: on, disabled: state === "within" }}
      disabled={state === "within"}
      hitSlop={8}
      onPress={() => picking.toggle(item)}
      style={({ pressed }) => [
        styles.button,
        onMedia && styles.onMedia,
        on && styles.on,
        state === "within" && styles.within,
        pressed && styles.pressed,
      ]}
    >
      <SharedIcon name={on ? "check" : "plus"} size={14} color={on ? colors.onAccent : onMedia ? "#FFFFFF" : colors.text} />
    </Pressable>
  );
}

/** The ✓ that ends the picking, in the sheet's headers. */
export function PickDoneButton() {
  const picking = usePicking();
  if (picking == null) return null;
  return <DoneButton label="Done adding" onPress={picking.onDone} />;
}

/** A round accent ✓: what confirms a sheet or an edit, at the right of its header. */
export function DoneButton({ label, disabled = false, onPress }: { label: string; disabled?: boolean; onPress: () => void }) {
  const colors = useColors();
  const styles = useStyles();
  return (
    <Pressable
      accessibilityRole="button"
      accessibilityLabel={label}
      accessibilityState={{ disabled }}
      disabled={disabled}
      hitSlop={6}
      onPress={onPress}
      style={({ pressed }) => [styles.round, styles.done, disabled && styles.disabled, pressed && styles.pressed]}
    >
      <SharedIcon name="check" size={18} color={colors.onAccent} />
    </Pressable>
  );
}

/** A round ✕ with a rim: what cancels a sheet or an edit, at the left of its header. */
export function CancelButton({ label, onPress }: { label: string; onPress: () => void }) {
  const styles = useStyles();
  return (
    <Pressable
      accessibilityRole="button"
      accessibilityLabel={label}
      hitSlop={6}
      onPress={onPress}
      style={({ pressed }) => [styles.round, styles.cancel, pressed && styles.pressed]}
    >
      <SharedIcon name="close" size={16} />
    </Pressable>
  );
}

/** How many of each kind are marked: "1 album · 3 tracks". */
export function picksSummary(picks: Picks): string {
  const counts: Record<PickKind, number> = { track: 0, album: 0, artist: 0 };
  for (const item of picks.values()) counts[item.kind] += 1;
  return (["artist", "album", "track"] as const)
    .filter((kind) => counts[kind] > 0)
    .map((kind) => `${counts[kind]} ${kind}${counts[kind] === 1 ? "" : "s"}`)
    .join(" · ");
}

/**
 * In place of an album's or an artist's Play bar, in the Add music sheet:
 * one button that marks the whole of it, at the Play bar's place and size.
 */
export function PickBar({ item }: { item: PickItem }) {
  const picking = usePicking();
  const colors = useColors();
  const styles = useStyles();
  if (picking == null) return null;
  const state = pickState(picking.picks, item);
  const on = state !== "off";
  const noun = item.kind === "artist" ? "artist" : "album";
  return (
    <View style={styles.bar}>
      <Pressable
        accessibilityRole="checkbox"
        accessibilityState={{ checked: on, disabled: state === "within" }}
        disabled={state === "within"}
        onPress={() => picking.toggle(item)}
        style={({ pressed }) => [styles.barButton, !on && styles.barButtonOff, state === "within" && styles.within, pressed && styles.pressed]}
      >
        <SharedIcon name={on ? "check" : "plus"} size={16} color={on ? colors.onAccent : colors.text} />
        <Text style={[styles.barLabel, { color: on ? colors.onAccent : colors.text }]}>
          {state === "within" ? "Added with its artist" : on ? `Whole ${noun} added` : `Add ${noun}`}
        </Text>
      </Pressable>
    </View>
  );
}

/**
 * What a screen reader offers on a row that holds a pick button: the row is
 * one element (it opens), so marking is one of its actions.
 */
export function usePickAction(item: PickItem) {
  const picking = usePicking();
  if (picking == null || pickState(picking.picks, item) === "within") return {};
  const on = pickState(picking.picks, item) === "on";
  return {
    accessibilityActions: [{ name: "pick", label: on ? "Do not add" : "Add" }],
    onAccessibilityAction: (event: { nativeEvent: { actionName: string } }) => {
      if (event.nativeEvent.actionName === "pick") picking.toggle(item);
    },
  };
}

/**
 * What a screen reader says of a row that a tap marks (a track): a checkbox,
 * checked once marked, and not to be changed when marked with its album or artist.
 */
export function pickRowAccessibility(picks: Picks, item: PickItem) {
  const state = pickState(picks, item);
  const title = item.title || "Unknown";
  return {
    accessibilityRole: "checkbox" as const,
    accessibilityState: { checked: state !== "off", disabled: state === "within" },
    accessibilityLabel: state === "within" ? `${title}, added with its album or artist` : `Add ${title}`,
  };
}

/** Room a row keeps for its pick button. */
export const PICK_SLOT = 44;

/** A row's pick button, centered in its slot. */
export function PickSlot({ item }: { item: PickItem }) {
  const styles = useStyles();
  return (
    <View style={styles.slot}>
      <PickButton item={item} />
    </View>
  );
}

const useStyles = makeStyles((colors) => ({
  button: {
    alignItems: "center",
    borderColor: colors.text,
    borderRadius: 15,
    borderWidth: 1.5,
    height: 30,
    justifyContent: "center",
    width: 30,
  },
  // Over a cover: readable whatever the picture.
  onMedia: { backgroundColor: "rgba(0, 0, 0, 0.45)", borderColor: "#FFFFFF" },
  on: { backgroundColor: colors.accent, borderColor: colors.accent },
  within: { opacity: 0.5 },
  slot: { alignItems: "center", justifyContent: "center", width: PICK_SLOT },
  // The Play bar's measures (`PlayBar`).
  bar: { alignItems: "center", flexDirection: "row", height: 68, paddingHorizontal: GUTTER },
  barButton: {
    alignItems: "center",
    backgroundColor: colors.accent,
    borderRadius: 22,
    flex: 1,
    flexDirection: "row",
    gap: 8,
    height: 44,
    justifyContent: "center",
  },
  barButtonOff: { backgroundColor: colors.raised },
  barLabel: { fontSize: 15, fontWeight: "600" },
  round: { alignItems: "center", borderRadius: 18, height: 36, justifyContent: "center", width: 36 },
  done: { backgroundColor: colors.accent },
  cancel: { borderColor: colors.lineStrong, borderWidth: 1 },
  disabled: { opacity: 0.4 },
  pressed: { opacity: 0.65 },
}));
