import SharedIcon from "./SharedIcon";
import React, { useEffect, useState } from "react";
import { Alert, Pressable, ScrollView, StyleSheet, Text, View } from "react-native";
import Svg, { Circle, Path, Rect } from "react-native-svg";

import { ActionRow, MUTED, RED, SheetFrame, SheetTitle, TEXT } from "./Sheet";
import { TagPickerView, TextEntryView } from "./TagSheets";

import { tapeMobileClient, type Scope } from "@/src/tape/client";
import {
  cancelDownloads,
  confirmRemoval,
  formatBytes,
  fraction,
  requestDownload,
  tracksText,
  unavailable,
} from "@/src/tape/downloads";
import {
  confirmDeleteTag,
  MAX_TAG_DESCRIPTION_CHARS,
  MAX_TAG_NAME_CHARS,
  normalizeTagDescription,
} from "@/src/tape/tags";
import type {
  AppDto,
  CollectionFilesDto,
  DownloadPlanDto,
  RemovalPlanDto,
  TagDto,
  TrackRowDto,
} from "@/src/tape/types";
import { errorMessage, useApp, useDevices, useDownloads, useReceived } from "@/src/tape/useAppSnapshot";

// The downloads' colors, as in the validated mock.
const BLUE = "#82AAFF";
const WARN = "#E8B35C";
const DIM = "#566072";

/** Runs a download action; a failure is shown. */
export function act(action: () => Promise<unknown>) {
  action().catch((error) => Alert.alert("Tape", errorMessage(error)));
}

// Shared catalog icons; file-specific marks use a 14-unit grid.

const PATHS = {
  retry: "M11.5 7a4.5 4.5 0 1 1-1.3-3.2M11.5 2v2.5H9",
  trash: "M2.5 4h9M5.5 4V2.5h3V4M3.8 4l.6 7.5h5.2l.6-7.5",
  minus: "M4 7h6",
} as const;

export function Icon({ name, size = 14, color = TEXT }: { name: keyof typeof PATHS; size?: number; color?: string }) {
  return (
    <Svg width={size} height={size} viewBox="0 0 14 14" fill="none">
      <Path d={PATHS[name]} stroke={color} strokeWidth={1.5} strokeLinecap="round" strokeLinejoin="round" />
    </Svg>
  );
}

/** No device can provide the file now. */
function OffIcon({ size = 14 }: { size?: number }) {
  return (
    <Svg width={size} height={size} viewBox="0 0 14 14" fill="none">
      <Circle cx={7} cy={7} r={5} stroke={DIM} strokeWidth={1.5} />
      <Path d="M3.5 10.5l7-7" stroke={DIM} strokeWidth={1.5} strokeLinecap="round" />
    </Svg>
  );
}

/** Some of a collection's files are here. */
function HalfDisc({ size = 12, color = MUTED }: { size?: number; color?: string }) {
  return (
    <Svg width={size} height={size} viewBox="0 0 14 14" fill="none">
      <Circle cx={7} cy={7} r={5} stroke={color} strokeWidth={1.5} />
      <Path d="M7 2a5 5 0 0 1 0 10z" fill={color} />
    </Svg>
  );
}

/**
 * A download's ring: the share done clockwise from the top over a faint
 * circle, or, for `null`, a dashed circle (asked for, not started). `stop`
 * adds the square that says a tap stops it.
 */
export function ProgressRing({
  size,
  share,
  color = BLUE,
  stop = false,
}: {
  size: number;
  share: number | null;
  color?: string;
  stop?: boolean;
}) {
  const circumference = 2 * Math.PI * 5.5;
  return (
    <Svg width={size} height={size} viewBox="0 0 14 14" fill="none">
      {share == null ? (
        <Circle cx={7} cy={7} r={5.5} stroke={color} strokeWidth={1.4} strokeDasharray="1.6 2.3" />
      ) : (
        <>
          <Circle cx={7} cy={7} r={5.5} stroke={color} strokeWidth={1.4} opacity={0.25} />
          <Circle
            cx={7}
            cy={7}
            r={5.5}
            stroke={color}
            strokeWidth={1.4}
            strokeDasharray={`${share * circumference} ${circumference}`}
            transform="rotate(-90 7 7)"
          />
        </>
      )}
      {stop ? <Rect x={5.4} y={5.4} width={3.2} height={3.2} fill={color} /> : null}
    </Svg>
  );
}

// --- A track's file -------------------------------------------------------

/**
 * Where a track's file is: nothing when here; to download; a dashed circle
 * while it waits, then a ring per byte; failed; missing; or no device can
 * provide it. Only this icon renders again as bytes arrive.
 */
export const TrackFileIcon = React.memo(function TrackFileIcon({ track }: { track: TrackRowDto }) {
  const received = useReceived(track.file === "downloading" ? track.blob : null);
  const devices = useDevices();
  switch (track.file) {
    case "local":
      return null;
    case "downloading":
      return <ProgressRing size={16} share={received} />;
    case "failed":
      return <SharedIcon name="warning" size={14} color={RED} />;
    case "missing":
      return <SharedIcon name="warning" size={14} color={WARN} />;
    case "remote":
      return unavailable(track, devices) ? <OffIcon /> : <SharedIcon name="download" size={14} />;
  }
});

/** What a row's file says, for its accessibility label. */
export function fileLabel(track: TrackRowDto) {
  switch (track.file) {
    case "local":
      return "On this phone";
    case "downloading":
      return "Downloading, tap to stop";
    case "failed":
      return `Download failed: ${track.failure ?? ""}. Tap to retry`;
    case "missing":
      return "Gone from this phone, tap to download again";
    case "remote":
      return "Tap to download";
  }
}

// --- A collection ---------------------------------------------------------

/** A small mark on an album: ✓ all here, half-disc some, nothing when none. */
export function CollectionBadge({ files }: { files: CollectionFilesDto }) {
  if (files.allHere) return <SharedIcon name="check" size={12} color={MUTED} />;
  if (files.local > 0) return <HalfDisc />;
  return null;
}

/**
 * A collection's round button and what it says: download what is missing
 * (its size shown first), a ring while downloading (a tap stops this
 * collection), ✓ when all is here (a tap offers removal).
 */
export function CollectionButton({ scope, name, files }: { scope: Scope; name: string; files: CollectionFilesDto }) {
  const { downloadState: state, local, tracks } = files;
  if (state.kind === "empty") return null;
  const remove = () => act(() => confirmRemoval(scope, name));
  let icon: React.ReactNode;
  let lines: [string, string];
  let onPress: () => void;
  let label: string;
  switch (state.kind) {
    case "partial":
      icon = <SharedIcon name="download" size={18} />;
      lines = [`${local} of ${tracks} on this phone`, `${state.missingTracks} more · ${formatBytes(state.missingBytes)}`];
      onPress = () => act(() => requestDownload(scope));
      label = `Download ${tracksText(state.missingTracks)}, ${formatBytes(state.missingBytes)}`;
      break;
    case "downloading":
      icon = <ProgressRing size={24} share={fraction(files.localBytes, files.bytes)} stop />;
      lines = [`Downloading ${tracksText(files.downloading)}`, `${local} of ${tracks} on this phone`];
      onPress = () => act(() => cancelDownloads(scope));
      label = "Stop downloading";
      break;
    case "allHere":
      icon = <SharedIcon name="check" size={18} />;
      lines = ["On this phone", formatBytes(files.localBytes)];
      onPress = remove;
      label = "On this phone. Remove from this phone";
      break;
  }
  return (
    <View pointerEvents="box-none" style={styles.collection}>
      <Pressable
        accessibilityRole="button"
        accessibilityLabel={label}
        onPress={onPress}
        onLongPress={files.local > 0 ? remove : undefined}
        style={({ pressed }) => [styles.round, state.kind === "downloading" && styles.roundOn, pressed && styles.pressed]}
      >
        {icon}
      </Pressable>
      {/* The text takes no touch: on a page's heading a swipe on it scrolls. */}
      <View pointerEvents="none">
        <Text style={styles.info}>{lines[0]}</Text>
        <Text style={styles.info}>{lines[1]}</Text>
      </View>
    </View>
  );
}

// --- Long-press actions ---------------------------------------------------

export type ActionsTarget = {
  scope: Scope;
  name: string;
  /** The tag of a long press on a tag: its own actions come with the files'. */
  tag?: TagDto;
  /** A page to open on, in place of the actions. */
  page?: "addToTag";
};

/** The pages of the sheet besides its actions. */
type Page = "tags" | "addToTag" | "newTag" | "rename" | "description";

/** What "Play next" and "Add to queue" take: a track, an album or one tag. */
function queueSource(scope: Scope): { kind: "track" | "album" | "tag"; id: string } | null {
  if (scope.kind === "track" || scope.kind === "album") return { kind: scope.kind, id: scope.id };
  if (scope.kind === "tags") {
    const ids = JSON.parse(scope.id) as string[];
    if (ids.length === 1) return { kind: "tag", id: ids[0] };
  }
  return null;
}

/** Whether some of a scope's files are on this phone, removable or kept. */
function isLocal(plan: RemovalPlanDto) {
  return plan.tracks > 0 || plan.autoKept > 0 || plan.playing != null;
}

/** Rows asked for around a track whose neighbour is not loaded. */
const NEIGHBOUR_WINDOW = 100;

/**
 * Where the track stands in the one tag the songs are listed by: its
 * neighbours when they are loaded, to move it past one of them. At the edge
 * of the loaded rows that is not the listing's, a neighbour exists but is
 * not loaded: `wanted` is then the range to ask the core for.
 */
function tagOrderNeighbours(app: AppDto | null, trackId: string) {
  const data = app?.library.data;
  const selected = app?.library.listingTags ?? [];
  if (data?.kind !== "track" || data.sortAttribute !== "tagOrder" || selected.length !== 1) return null;
  const index = data.rows.findIndex((row) => row.id === trackId);
  if (index < 0) return null;
  const position = data.visibleStart + index;
  const previous = data.rows[index - 1] ?? null;
  const next = data.rows[index + 1] ?? null;
  const missing = (previous == null && position > 0) || (next == null && position < data.totalCount - 1);
  return {
    tagId: selected[0],
    previous,
    next,
    wanted: missing
      ? { start: Math.max(0, position - NEIGHBOUR_WINDOW), end: Math.min(data.totalCount, position + NEIGHBOUR_WINDOW + 1) }
      : null,
  };
}

/**
 * The actions of a track, an album, an artist or a tag: both verbs of its
 * files, with their sizes from the plans (download what is missing, remove
 * what is here), then those of the library: tags and their order. Choosing
 * the tags, a name or a description turns the sheet to that page.
 */
export function FileActions({ target, onClose }: { target: ActionsTarget | null; onClose: () => void }) {
  const { content, ownScroll, onBack } = useFileActions(target, onClose);
  return (
    <SheetFrame visible={target != null} ownScroll={ownScroll} onClose={onClose} onBack={onBack}>
      {content}
    </SheetFrame>
  );
}

/**
 * The pages of [`FileActions`] without their frame: what the sheet shows for
 * `target` (nothing for `null`), whether the frame scrolls it itself, and what
 * the system's back button does. A sheet that has a page of its own for the
 * actions (the Library's "Show") uses this inside its frame: a modal is never
 * opened over a modal.
 */
export function useFileActions(target: ActionsTarget | null, onClose: () => void) {
  const app = useApp();
  const queue = target == null ? null : queueSource(target.scope);
  // The plans of the target they were counted for.
  const [counted, setCounted] = useState<{
    target: ActionsTarget;
    plans?: { download: DownloadPlanDto; removal: RemovalPlanDto };
    error?: string;
  } | null>(null);
  useEffect(() => {
    if (target == null) return;
    let current = true;
    Promise.all([tapeMobileClient.planDownload(target.scope), tapeMobileClient.planRemoval(target.scope)]).then(
      ([download, removal]) => current && setCounted({ target, plans: { download, removal } }),
      (error) => current && setCounted({ target, error: errorMessage(error) }),
    );
    return () => {
      current = false;
    };
  }, [target]);
  const plans = counted?.target === target ? counted.plans : undefined;
  const failure = counted?.target === target ? counted.error : undefined;

  // The page chosen for the target it was chosen on: another target starts
  // on its own.
  const [chosen, setChosen] = useState<{ target: ActionsTarget; page: Page | null } | null>(null);
  const page: Page | null = chosen?.target === target ? chosen.page : (target?.page ?? null);
  const turnTo = (next: Page | null) => target != null && setChosen({ target, page: next });

  const choose = (action: () => Promise<unknown>) => {
    onClose();
    act(action);
  };

  const scope = target?.scope;
  const trackId = scope?.kind === "track" ? scope.id : null;
  const albumId = scope?.kind === "album" ? scope.id : null;
  // The tag as it is now: the one pressed may have been renamed or deleted since.
  const tags = app?.tags.tags;
  const tag = target?.tag != null ? tags?.find((known) => known.id === target.tag?.id) : undefined;
  const tagGone = target?.tag != null && tags != null && tag == null;
  useEffect(() => {
    if (tagGone) onClose();
  }, [tagGone, onClose]);

  // A neighbour past the loaded rows is asked for while the sheet is open.
  const order = trackId != null ? tagOrderNeighbours(app, trackId) : null;
  const wantedStart = order?.wanted?.start;
  const wantedEnd = order?.wanted?.end;
  const catalogVersion = app?.library.version;
  useEffect(() => {
    if (catalogVersion == null || wantedStart == null || wantedEnd == null) return;
    act(() => tapeMobileClient.dispatchLibrary({
      kind: "setRange", version: catalogVersion, start: wantedStart, end: wantedEnd,
    }));
  }, [catalogVersion, wantedStart, wantedEnd]);

  // Back a page; from the page the sheet opened on, it closes.
  const goBack = () => {
    if (page === "addToTag" && target?.page === "addToTag") onClose();
    else turnTo(page === "newTag" ? (trackId != null ? "tags" : "addToTag") : null);
  };

  let content: React.ReactNode;
  if (target != null && page === "tags" && trackId != null) {
    content = (
      <TagPickerView
        title="Tags"
        subtitle={target.name}
        tags={tags ?? []}
        checked={app?.trackTags.trackId === trackId ? new Set(app.trackTags.tagIds) : null}
        toggle
        onBack={goBack}
        onPick={(picked) => act(() => tapeMobileClient.toggleTrackTag(trackId, picked.id))}
        onNew={() => turnTo("newTag")}
      />
    );
  } else if (target != null && page === "addToTag" && albumId != null) {
    content = (
      <TagPickerView
        title="Add to tag"
        subtitle={target.name}
        tags={tags ?? []}
        checked={null}
        toggle={false}
        onBack={goBack}
        onPick={(picked) => choose(() => tapeMobileClient.addAlbumToTag(picked.id, albumId))}
        onNew={() => turnTo("newTag")}
      />
    );
  } else if (target != null && page === "newTag" && (trackId != null || albumId != null)) {
    content = (
      <TextEntryView
        key={`newTag:${target.scope.kind}:${target.scope.id}`}
        title="New tag"
        placeholder="Tag name"
        submitLabel="Create"
        maxLength={MAX_TAG_NAME_CHARS}
        onBack={goBack}
        onSubmit={(name) => {
          // The tag and its first content are created in one command.
          act(() =>
            tapeMobileClient.createTag(
              name,
              trackId != null ? { kind: "track", id: trackId } : { kind: "album", id: albumId! },
            ),
          );
          // A track's tags stay open, with the new one; an album's sheet is done.
          if (trackId != null) turnTo("tags");
          else onClose();
        }}
      />
    );
  } else if (target != null && page === "rename" && tag != null) {
    content = (
      <TextEntryView
        key={`rename:${tag.id}`}
        title="Rename tag"
        placeholder="Tag name"
        initialValue={tag.name}
        submitLabel="Rename"
        maxLength={MAX_TAG_NAME_CHARS}
        onBack={goBack}
        onSubmit={(name) => {
          if (name !== tag.name) act(() => tapeMobileClient.renameTag(tag.id, name));
          onClose();
        }}
      />
    );
  } else if (target != null && page === "description" && tag != null) {
    content = (
      <TextEntryView
        key={`description:${tag.id}`}
        title="Description"
        message="Leave it empty to remove the description."
        placeholder="Add a description"
        initialValue={tag.description ?? ""}
        submitLabel="Save"
        multiline
        allowEmpty
        normalize={normalizeTagDescription}
        maxLength={MAX_TAG_DESCRIPTION_CHARS}
        onBack={goBack}
        onSubmit={(description) => {
          act(() => tapeMobileClient.setTagDescription(tag.id, description === "" ? null : description));
          onClose();
        }}
      />
    );
  } else {
    content = (
      <>
        <SheetTitle>{target?.name}</SheetTitle>
        {failure != null ? (
          <Text style={[styles.muted, { color: RED }]}>{failure}</Text>
        ) : plans == null ? (
          <Text style={styles.muted}>Counting the files…</Text>
        ) : (
          <>
            {queue != null && (app?.tracklist.totalCount ?? 0) > 0 && isLocal(plans.removal) ? (
              <>
                <ActionRow icon={<SharedIcon name="download" size={14} />} text="Play next" onPress={() => choose(() => tapeMobileClient.queueSource(queue.kind, queue.id, true))} />
                {(app?.tracklist.queueLen ?? 0) > 0 ? (
                  <ActionRow icon={<SharedIcon name="download" size={14} />} text="Add to queue" onPress={() => choose(() => tapeMobileClient.queueSource(queue.kind, queue.id, false))} />
                ) : null}
              </>
            ) : null}
            {plans.download.tracks > 0 && target != null ? (
              <ActionRow
                icon={<SharedIcon name="download" size={14} />}
                text={`Download ${tracksText(plans.download.tracks)}`}
                detail={formatBytes(plans.download.bytes)}
                onPress={() => choose(() => requestDownload(target.scope))}
              />
            ) : null}
            {isLocal(plans.removal) && target != null ? (
              <ActionRow
                icon={<Icon name="trash" color={RED} />}
                text="Remove from this phone"
                detail={plans.removal.tracks > 0 ? formatBytes(plans.removal.bytes) : undefined}
                danger
                onPress={() => choose(() => confirmRemoval(target.scope, target.name))}
              />
            ) : null}
            {plans.download.tracks === 0 && !isLocal(plans.removal) ? (
              <Text style={styles.muted}>Nothing to download or remove.</Text>
            ) : null}
          </>
        )}
        {trackId != null && order?.previous != null ? (
          <ActionRow
            icon={<Chevron turn="-90deg" />}
            text="Move up"
            onPress={() => choose(() => tapeMobileClient.moveTracksInTag(order.tagId, [trackId], "before", order.previous!.id))}
          />
        ) : null}
        {trackId != null && order?.next != null ? (
          <ActionRow
            icon={<Chevron turn="90deg" />}
            text="Move down"
            onPress={() => choose(() => tapeMobileClient.moveTracksInTag(order.tagId, [trackId], "after", order.next!.id))}
          />
        ) : null}
        {trackId != null ? (
          <ActionRow
            icon={<SharedIcon name="tag" size={14} />}
            text="Tags…"
            onPress={() => {
              turnTo("tags");
              act(() => tapeMobileClient.loadTrackTags(trackId));
            }}
          />
        ) : null}
        {albumId != null ? (
          <ActionRow icon={<SharedIcon name="tag" size={14} />} text="Add to tag…" onPress={() => turnTo("addToTag")} />
        ) : null}
        {tag != null ? (
          <>
            {/* The whole library is kept: a tag's choice would change nothing. */}
            {!app?.autoDownloadLibrary ? (
              <ActionRow
                icon={<SharedIcon name={tag.autoDownload ? "close" : "download"} size={14} />}
                text={tag.autoDownload ? "Stop keeping on this phone" : "Keep on this phone"}
                onPress={() => choose(() => tapeMobileClient.setAutoDownloadTag(tag.id, !tag.autoDownload))}
              />
            ) : null}
            <ActionRow icon={<SharedIcon name="tag" size={14} />} text="Rename…" onPress={() => turnTo("rename")} />
            <ActionRow icon={<SharedIcon name="tag" size={14} />} text="Edit description…" onPress={() => turnTo("description")} />
            <ActionRow
              icon={<Icon name="trash" color={RED} />}
              text="Delete tag…"
              danger
              onPress={() => confirmDeleteTag(tag, onClose)}
            />
          </>
        ) : null}
      </>
    );
  }
  return {
    content,
    ownScroll: page === "tags" || page === "addToTag",
    onBack: page != null ? goBack : undefined,
  };
}

/** An arrow pointing up (`-90deg`) or down. */
function Chevron({ turn }: { turn: string }) {
  return (
    <View style={{ transform: [{ rotate: turn }] }}>
      <SharedIcon name="chevron" size={14} />
    </View>
  );
}

// --- The top bars' button and the overview --------------------------------

/**
 * The downloads' button for a top bar, while there are some: the share
 * done, a red dot when some failed. Its place is kept when there are none,
 * so that nothing moves when it appears.
 */
export function DownloadsButton() {
  const downloads = useDownloads();
  const [open, setOpen] = useState(false);
  const close = () => {
    setOpen(false);
    // The failures it showed are seen.
    act(() => tapeMobileClient.clearDownloadFailures());
  };
  const done = fraction(downloads.doneBytes, downloads.doneBytes + downloads.remainingBytes);
  return (
    <View style={styles.slot}>
      {downloads.active ? (
        <Pressable
          accessibilityRole="button"
          accessibilityLabel={`Downloads, ${downloads.remaining} files left`}
          hitSlop={6}
          onPress={() => setOpen(true)}
          style={({ pressed }) => [styles.slotButton, pressed && styles.pressed]}
        >
          <ProgressRing size={26} share={done} />
          <View style={styles.slotArrow}>
            <SharedIcon name="download" size={11} />
          </View>
          {downloads.failures.length > 0 ? <View style={styles.dot} /> : null}
        </Pressable>
      ) : null}
      {open ? <DownloadsSheet onClose={close} /> : null}
    </View>
  );
}

/** What remains, the files running and those that failed. */
function DownloadsSheet({ onClose }: { onClose: () => void }) {
  const downloads = useDownloads();
  return (
    <SheetFrame ownScroll onClose={onClose}>
      <View style={styles.sheetHeader}>
        <SheetTitle>Downloads</SheetTitle>
        {downloads.remaining > 0 ? (
          <Pressable accessibilityRole="button" accessibilityLabel="Cancel all downloads" hitSlop={8} onPress={() => act(() => tapeMobileClient.cancelAllDownloads())}>
            <Text style={styles.link}>Cancel all</Text>
          </Pressable>
        ) : null}
      </View>
      <ScrollView keyboardShouldPersistTaps="handled" contentContainerStyle={styles.sheetList}>
        {downloads.paused ? <Text style={[styles.muted, { color: WARN }]}>{downloads.paused}</Text> : null}
        <Text style={styles.muted}>
          {downloads.remaining === 0
            ? "Nothing left to download"
            : `${downloads.remaining} files left · ${formatBytes(downloads.remainingBytes)}`}
        </Text>
        {downloads.message ? <Text style={styles.muted}>{downloads.message}</Text> : null}
        {downloads.running.map((file) => (
          <View key={file.blob} style={styles.fileRow}>
            <View style={styles.fileText}>
              <Text numberOfLines={1} style={styles.actionText}>{file.title}</Text>
              <Text style={styles.small}>{`${formatBytes(file.received)} of ${formatBytes(file.size)}`}</Text>
              <View style={styles.bar}>
                <View style={[styles.barFill, { width: `${fraction(file.received, file.size) * 100}%` }]} />
              </View>
            </View>
            <Pressable
              accessibilityRole="button"
              accessibilityLabel={`Stop downloading ${file.title}`}
              hitSlop={10}
              onPress={() => act(() => cancelDownloads({ kind: "file", id: file.blob }))}
            >
              <SharedIcon name="close" size={14} color={MUTED} />
            </Pressable>
          </View>
        ))}
        {downloads.failures.map((file) => (
          <View key={file.blob} style={styles.fileRow}>
            <SharedIcon name="warning" size={14} color={RED} />
            <View style={styles.fileText}>
              <Text numberOfLines={1} style={styles.actionText}>{file.title}</Text>
              <Text numberOfLines={2} style={[styles.small, { color: RED }]}>{file.reason}</Text>
            </View>
            <Pressable
              accessibilityRole="button"
              accessibilityLabel={`Retry ${file.title}`}
              hitSlop={10}
              onPress={() => act(() => requestDownload({ kind: "file", id: file.blob }))}
            >
              <Icon name="retry" />
            </Pressable>
          </View>
        ))}
        <Text style={[styles.small, { color: DIM }]}>Downloads continue in the background.</Text>
      </ScrollView>
    </SheetFrame>
  );
}

const styles = StyleSheet.create({
  pressed: { opacity: 0.6 },
  collection: { flexDirection: "row", alignItems: "center", gap: 12 },
  round: {
    alignItems: "center",
    borderColor: "#3C4960",
    borderRadius: 20,
    borderWidth: 1.5,
    height: 40,
    justifyContent: "center",
    width: 40,
  },
  roundOn: { backgroundColor: "#33456A", borderColor: "#3F5683" },
  info: { color: MUTED, fontSize: 12 },
  sheetHeader: { alignItems: "baseline", flexDirection: "row", justifyContent: "space-between" },
  sheetList: { gap: 8, paddingBottom: 8 },
  link: { color: BLUE, fontSize: 14 },
  muted: { color: MUTED, fontSize: 13 },
  small: { color: MUTED, fontSize: 12 },
  actionText: { color: TEXT, fontSize: 15 },
  fileRow: {
    alignItems: "center",
    borderTopColor: "#262E3C",
    borderTopWidth: 1,
    flexDirection: "row",
    gap: 10,
    paddingTop: 8,
  },
  fileText: { flex: 1, gap: 3, minWidth: 0 },
  bar: { backgroundColor: "#33405A", borderRadius: 2, height: 3, overflow: "hidden" },
  barFill: { backgroundColor: BLUE, height: 3 },
  slot: { alignItems: "center", height: 36, justifyContent: "center", width: 36 },
  slotButton: { alignItems: "center", height: 36, justifyContent: "center", width: 36 },
  slotArrow: { position: "absolute" },
  dot: { backgroundColor: RED, borderRadius: 3, height: 6, position: "absolute", right: 3, top: 3, width: 6 },
});
