import * as Haptics from "expo-haptics";
import { useRouter } from "expo-router";
import React, { useEffect, useRef, useState } from "react";
import {
  ActivityIndicator,
  Keyboard,
  Platform,
  Pressable,
  ScrollView,
  StyleSheet,
  View,
  type GestureResponderEvent,
} from "react-native";
import Animated, { FadeIn } from "react-native-reanimated";

import type { OpenPage } from "@/src/navigation/routes";
import { act, Icon } from "./Downloads";
import { Item, PopupMenu, Separator, usePopupMenuStyles, type PopupAnchor } from "./PopupMenu";
import SharedIcon from "./SharedIcon";
import { Text, TextInput } from "./Text";
import { makeStyles, useColors } from "./theme";
import { Image } from "expo-image";
import Svg, { Circle } from "react-native-svg";

import { tagScope, tapeMobileClient, type Scope } from "@/src/tape/client";
import { confirmDeleteTracks, confirmRemoval, formatBytes, requestDownload, tracksText } from "@/src/tape/downloads";
import { listText, plural } from "@/src/tape/format";
import { confirmDeleteTag, MAX_TAG_NAME_CHARS, normalizeTagName, useTagText } from "@/src/tape/tags";
import { sendMusic } from "@/src/tape/share";
import type {
  AppDto,
  ArtistLinkDto,
  ArtworkDto,
  DownloadPlanDto,
  RemovalPlanDto,
  SearchTrackDto,
  TagSummaryDto,
  TracklistEntryDto,
  TrackRowDto,
} from "@/src/tape/types";
import { artworkUri } from "@/src/tape/artwork";
import { remotePlayable } from "@/src/tape/availability";
import { errorMessage, useApp } from "@/src/tape/useAppSnapshot";

/** The cover in the menu's heading, in dp. */
const COVER_SIZE = 58;

/** What a menu is about: a track, an album, a tag or an artist. */
export type MenuSubject =
  | {
      kind: "track";
      id: string;
      title: string;
      artist: string;
      blob?: string | null;
      /** Empty when the row does not say (a search result). */
      album: string;
      albumId: string | null;
      /** The pages of its artists, one "Go to" each. */
      artists: ArtistLinkDto[];
      artwork: ArtworkDto | null;
    }
  | { kind: "album"; id: string; title: string; artist: string; artwork: ArtworkDto | null }
  | { kind: "tag"; id: string; title: string; trackCount: number; artwork: ArtworkDto | null }
  | { kind: "artist"; id: string; title: string; trackCount: number; artwork: ArtworkDto | null };

/**
 * A menu, where the long press was. `start: "tags"` opens it on its tags
 * (the player's tag button): going back from them closes it.
 */
export type MenuTarget = { subject: MenuSubject; x: number; y: number; start?: "tags" };

export type MenuPress = { nativeEvent: Pick<GestureResponderEvent["nativeEvent"], "pageX" | "pageY"> };

/** The menu target of a long press on `subject`. */
export function menuAt(subject: MenuSubject, event: MenuPress): MenuTarget {
  return { subject, x: event.nativeEvent.pageX, y: event.nativeEvent.pageY };
}

/** The menu subject of a track row, of a track found by a search, or of a tracklist entry. */
export function trackSubject(track: TrackRowDto | SearchTrackDto | TracklistEntryDto): MenuSubject {
  return {
    kind: "track",
    id: track.id,
    blob: "blob" in track ? track.blob : null,
    title: track.title,
    artist: track.artist,
    album: "album" in track ? (track.album ?? "") : "",
    albumId: track.albumId,
    artists: track.artists,
    artwork: track.artwork,
  };
}

/** The menu subject of an album. */
export function albumSubject(id: string, title: string, artist: string, artwork: ArtworkDto | null): MenuSubject {
  return { kind: "album", id, title, artist, artwork };
}

/** The menu subject of a tag. */
export function tagSubject(tag: TagSummaryDto): MenuSubject {
  return { kind: "tag", id: tag.id, title: tag.name, trackCount: tag.files.tracks, artwork: tag.artwork };
}

/** The menu subject of an artist. */
export function artistSubject(id: string, name: string, trackCount: number, artwork: ArtworkDto | null): MenuSubject {
  return { kind: "artist", id, title: name, trackCount, artwork };
}

/** What the files of a subject are about, for its plans and its download. */
function subjectScope(subject: MenuSubject): Scope {
  return subject.kind === "tag" ? tagScope(subject.id) : { kind: subject.kind, id: subject.id };
}

/** What the subject's files are on this phone: what would download, what would go. */
type Plans = { download: DownloadPlanDto; removal: RemovalPlanDto };

/** The plans of `subject`, counted as the menu opens; `null` meanwhile. */
function usePlans(subject: MenuSubject): { plans: Plans | null; failure: string | null } {
  const [counted, setCounted] = useState<{ plans: Plans | null; failure: string | null }>({ plans: null, failure: null });
  const { kind, id } = subjectScope(subject);
  useEffect(() => {
    let current = true;
    const scope = { kind, id };
    Promise.all([tapeMobileClient.planDownload(scope), tapeMobileClient.planRemoval(scope)]).then(
      ([download, removal]) => current && setCounted({ plans: { download, removal }, failure: null }),
      (error) => current && setCounted({ plans: null, failure: errorMessage(error) }),
    );
    return () => {
      current = false;
    };
  }, [kind, id]);
  return counted;
}

/** Whether some of the files are on this phone: they play, and can go. */
function isLocal(removal: RemovalPlanDto) {
  return removal.tracks > 0 || removal.autoKept > 0 || removal.playing != null;
}

/** The menu's pages: its actions, the tags, a new tag's name. */
type Page = "actions" | "tags" | "newTag";

/**
 * A menu opened on the tracklist: the track is on it already, so it has no
 * Play next nor Add to queue; `onRemove` takes it off, `null` for the one playing.
 */
export type TracklistMenu = { onRemove: (() => void) | null };

/** The page a menu was opened on, whose own navigation is left out. */
export type MenuPage = { kind: "album" | "artist" | "tag"; id: string };

/**
 * Long-press a track, album, tag or artist to open this menu. Its heading
 * opens the subject's page (a track's album) unless already on that page.
 * The menu offers queue actions, navigation to artists and tag editing.
 * Users can download missing files from the listed devices and share or
 * remove files stored here.
 * Tags are a page of the menu: a tap checks or unchecks a track's tag, or
 * adds an album to a tag; a new tag can be made there.
 *
 * `onOpen` opens an album, artist or tag page; `page` is the page the subject is
 * listed on, whose own navigation is left out. `onEditTag` edits a tag on its
 * page: where it is given, a tag's menu has Edit. `tracklist`: opened on a
 * tracklist entry.
 */
export function CatalogMenu({
  target,
  page,
  tracklist,
  onOpen,
  onEditTag,
  onClose,
}: {
  target: MenuTarget | null;
  page?: MenuPage | null;
  tracklist?: TracklistMenu | null;
  onOpen: OpenPage;
  onEditTag?: (tagId: string) => void;
  onClose: () => void;
}) {
  // The menu shown, with its tracklist entry's actions: they stay while it
  // fades out after `target` is gone.
  const [shown, setShown] = useState(target);
  const [shownTracklist, setShownTracklist] = useState(tracklist ?? null);
  // The page of the menu shown; a new menu starts on its actions.
  const [view, setView] = useState<Page>("actions");
  if (target != null && (target !== shown || (tracklist ?? null) !== shownTracklist)) {
    if (target !== shown) setView(target.start ?? "actions");
    setShown(target);
    setShownTracklist(tracklist ?? null);
  }
  // The page the menu opened on: back from it closes the menu.
  const first: Page = shown?.start ?? "actions";
  // What a choice does once the menu is gone: an alert shows after it on
  // iOS, which shows nothing while a modal is going.
  const after = useRef<(() => void) | null>(null);
  const runAfter = () => {
    after.current?.();
    after.current = null;
  };

  useEffect(() => {
    if (target == null) return;
    void Haptics.impactAsync(Haptics.ImpactFeedbackStyle.Medium).catch(() => {});
    if (target.start === "tags" && target.subject.kind === "track") {
      const trackId = target.subject.id;
      act(() => tapeMobileClient.loadTrackTags(trackId));
    }
  }, [target]);

  const dismissed = () => {
    setShown(null);
    if (Platform.OS !== "ios") runAfter();
  };
  const choose = (action: () => void, whenGone = false) => {
    if (whenGone) after.current = action;
    else action();
    onClose();
  };
  // The system's back button goes back a page, and from the actions closes.
  const back = () => {
    if (view === "newTag") setView("tags");
    else if (view !== first) setView("actions");
    else onClose();
  };

  return (
    <PopupMenu
      anchor={target}
      cardKey={shown == null ? undefined : `${shown.subject.kind}:${shown.subject.id}:${shown.x}:${shown.y}`}
      onClose={onClose}
      onBack={back}
      onGone={dismissed}
      onDismiss={Platform.OS === "ios" ? runAfter : undefined}
    >
      {shown != null ? (
        <MenuPages target={shown} page={page ?? null} tracklist={shownTracklist} view={view}
          onView={setView} choose={choose} onOpen={onOpen} onEditTag={onEditTag} />
      ) : null}
    </PopupMenu>
  );
}

function MenuPages({
  target,
  page,
  tracklist,
  view,
  onView: setView,
  choose,
  onOpen,
  onEditTag,
}: {
  target: MenuTarget;
  page: MenuPage | null;
  tracklist: TracklistMenu | null;
  view: Page;
  onView: (view: Page) => void;
  choose: (action: () => void, whenGone?: boolean) => void;
  onOpen: OpenPage;
  onEditTag?: (tagId: string) => void;
}) {
  const app = useApp();
  const subject = target.subject;
  // Counted once as the menu opens, not again on each return to its actions.
  const counted = usePlans(subject);

  return (
    view === "actions" ? (
      <Actions subject={subject} app={app} counted={counted} page={page} tracklist={tracklist} choose={choose} onOpen={onOpen} onEditTag={onEditTag} onTags={() => {
        setView("tags");
        if (subject.kind === "track") act(() => tapeMobileClient.loadTrackTags(subject.id));
      }} />
    ) : view === "tags" ? (
      <Tags
        subject={subject}
        app={app}
        // Opened on its tags, the menu has no page to go back to.
        onBack={target.start === "tags" ? null : () => setView("actions")}
        onNew={() => setView("newTag")}
      />
    ) : (
      <NewTag subject={subject} onBack={() => setView("tags")} />
    )
  );
}

/** The page tapping the menu's heading opens, or `null` when already on it or unavailable. */
function headingTarget(
  subject: MenuSubject,
  title: string,
  page: MenuPage | null,
): { route: MenuPage; title: string; track?: string; hint: string } | null {
  if (subject.kind === "track") {
    if (subject.albumId == null || (page?.kind === "album" && page.id === subject.albumId)) return null;
    return {
      route: { kind: "album", id: subject.albumId },
      title: subject.album,
      track: subject.id,
      hint: subject.album ? `Go to album ${subject.album}` : "Go to album",
    };
  }
  if (page?.kind === subject.kind && page.id === subject.id) return null;
  return {
    route: { kind: subject.kind, id: subject.id },
    title,
    hint: title ? `Go to ${title}` : `Go to ${subject.kind}`,
  };
}

function Actions({
  subject,
  app,
  counted,
  page,
  tracklist,
  choose,
  onOpen,
  onEditTag,
  onTags,
}: {
  subject: MenuSubject;
  app: AppDto | null;
  /** What its files are on this phone, `null` while they are counted. */
  counted: { plans: Plans | null; failure: string | null };
  page: MenuPage | null;
  tracklist: TracklistMenu | null;
  choose: (action: () => void, whenGone?: boolean) => void;
  onOpen: OpenPage;
  onEditTag?: (tagId: string) => void;
  onTags: () => void;
}) {
  const router = useRouter();
  const rowStyles = usePopupMenuStyles();
  const styles = useStyles();
  const colors = useColors();
  const { plans, failure } = counted;
  const local = plans != null && isLocal(plans.removal);
  // An empty tag has no files: no count shows, so no row appears then goes
  // while the card opens, which crashes Android's drawing.
  const noFiles = subject.kind === "tag" && subject.trackCount === 0;
  // Something plays: the queue is there to add to.
  const canQueue = (app?.remote.device ? remotePlayable(app, subject) : local) && (app?.tracklist.totalCount ?? 0) > 0;
  const scope = subjectScope(subject);
  // A track or an album: it has tags, and its tracks can be deleted.
  const ofTracks = subject.kind === "track" || subject.kind === "album";
  // The tag as it is now: renamed, or kept, since the long press.
  const tag = subject.kind === "tag" ? app?.tags.tags.find((known) => known.id === subject.id) : undefined;
  const headingTitle = tag?.name ?? subject.title;
  const openHeading = headingTarget(subject, headingTitle, page);
  const artists = subject.kind === "track"
    ? subject.artists.filter((artist) => !(page?.kind === "artist" && page.id === artist.id))
    : [];
  // On the tracklist, the track is queued already.
  const queueKind = tracklist != null ? null : subject.kind;
  const removeFromTracklist = tracklist?.onRemove ?? null;
  const queue = (next: boolean) => () => {
    if (queueKind == null) return;
    void Haptics.notificationAsync(Haptics.NotificationFeedbackType.Success).catch(() => {});
    act(() => tapeMobileClient.queueSource(queueKind, subject.id, next));
  };
  const detail =
    subject.kind === "tag" || subject.kind === "artist" ? plural(subject.trackCount, "track")
      : [subject.artist, subject.kind === "track" ? subject.album : ""].filter(Boolean).join(" · ") || "Unknown artist";
  const cover = artworkUri(subject.artwork, COVER_SIZE);
  const coverStyle = subject.kind === "artist" ? [styles.cover, styles.artistCover] : styles.cover;
  const headingContent = (
    <>
      {cover ? (
        <Image source={{ uri: cover }} contentFit="cover" style={coverStyle} />
      ) : (
        <View style={coverStyle}>
          <SharedIcon
            name={subject.kind === "artist" ? "person" : "waveform"}
            size={24}
            color={subject.kind === "artist" ? colors.muted : colors.faint}
          />
        </View>
      )}
      <View style={styles.headingText}>
        <Text numberOfLines={2} style={styles.title}>{headingTitle || "Unknown title"}</Text>
        <Text numberOfLines={1} style={styles.subtitle}>{detail}</Text>
      </View>
      {openHeading != null ? <SharedIcon name="chevron" size={14} color={colors.muted} /> : null}
    </>
  );

  return (
    // Never scrolls: the card slides to stay whole on the screen.
    <Animated.View entering={FadeIn.duration(140)} style={styles.page}>
      {/* What the menu is about: the screen behind it is blurred. */}
      {openHeading != null ? (
        <Pressable
          accessibilityRole="menuitem"
          accessibilityLabel={`${headingTitle || "Unknown title"}, ${detail}`}
          accessibilityHint={openHeading.hint}
          onPress={() => choose(() => onOpen(openHeading.route, openHeading.title, openHeading.track))}
          style={({ pressed }) => [styles.heading, pressed && rowStyles.pressed]}
        >
          {headingContent}
        </Pressable>
      ) : (
        <View style={styles.heading}>{headingContent}</View>
      )}
      {queueKind != null ? (
        <>
          <Separator />
          <Item icon={<SharedIcon name="next" size={18} />} text="Play next" disabled={!canQueue} onPress={() => choose(queue(true))} />
          {/* With no queue, adding to it is playing next: only Play next shows. */}
          {(app?.tracklist.queueLen ?? 0) > 0 ? (
            <Item icon={<SharedIcon name="queue" size={18} />} text="Add to queue" disabled={!canQueue} onPress={() => choose(queue(false))} />
          ) : null}
        </>
      ) : null}
      {removeFromTracklist != null ? (
        <>
          <Separator />
          <Item icon={<SharedIcon name="close" size={18} />} text="Remove from tracklist"
            onPress={() => choose(removeFromTracklist)} />
        </>
      ) : null}
      {artists.length > 0 ? <Separator /> : null}
      {artists.map((artist) => (
        <Item key={artist.id} icon={<SharedIcon name="person" size={18} />} text={`Go to ${artist.name}`}
          onPress={() => choose(() => onOpen({ kind: "artist", id: artist.id }, artist.name))} />
      ))}
      {ofTracks ? (
        <>
          <Separator />
          <Item icon={<SharedIcon name="tag" size={18} />} text="Tags" trailing={<SharedIcon name="chevron" size={14} color={colors.muted} />} onPress={onTags} />
        </>
      ) : null}
      {tag != null ? (
        <>
          <Separator />
          {/* The whole library is kept: a tag's choice would change nothing. */}
          {!app?.autoDownloadLibrary ? (
            <Item
              icon={<SharedIcon name={tag.autoDownload ? "close" : "download"} size={18} />}
              text={tag.autoDownload ? "Stop keeping on this phone" : "Keep on this phone"}
              onPress={() => choose(() => act(() => tapeMobileClient.setAutoDownloadTag(tag.id, !tag.autoDownload)))}
            />
          ) : null}
          {/* Its picture, name, description and tracks, on its page. */}
          {onEditTag != null ? (
            <Item icon={<SharedIcon name="pencil" size={18} />} text="Edit" onPress={() => choose(() => onEditTag(tag.id))} />
          ) : null}
        </>
      ) : null}
      {!noFiles && (failure != null || plans == null || plans.download.tracks > 0 || local)
        ? <Separator /> : null}
      {noFiles ? null : failure != null ? (
        <Text style={[styles.empty, rowStyles.danger]}>{failure}</Text>
      ) : plans == null ? (
        <View style={rowStyles.item}>
          <ActivityIndicator size="small" color={colors.muted} />
          <Text style={[rowStyles.itemText, styles.counting]}>Counting the files…</Text>
        </View>
      ) : (
        <>
          {plans.download.tracks > 0 ? (
            <>
              {/* Where it would come from, as reported: a download still
                  asks every member, so it stays possible without one. */}
              <Sources names={plans.download.sources} />
              <Item
                icon={<SharedIcon name="download" size={18} />}
                text={subject.kind === "track" ? "Download" : `Download ${tracksText(plans.download.tracks)}`}
                trailing={<Text style={rowStyles.size}>{formatBytes(plans.download.bytes)}</Text>}
                onPress={() => choose(() => act(() => requestDownload(scope)), true)}
              />
            </>
          ) : null}
          {local ? (
            <Item icon={<SharedIcon name="broadcast" size={18} />} text="Give to someone nearby"
              onPress={() => choose(() => act(() => sendMusic(router, subject.kind, subject.id)), true)} />
          ) : null}
          {local ? (
            <Item icon={<Icon name="trash" size={18} color={colors.error} />} text="Remove from this phone" danger
              trailing={plans.removal.tracks > 0 ? <Text style={rowStyles.size}>{formatBytes(plans.removal.bytes)}</Text> : undefined}
              onPress={() => choose(() => act(() => confirmRemoval(scope, subject.title)), true)} />
          ) : null}
        </>
      )}
      {ofTracks || tag != null ? <Separator /> : null}
      {ofTracks ? (
        <Item icon={<Icon name="trash" size={18} color={colors.error} />} text="Delete from library…" danger
          onPress={() => choose(() => act(() => confirmDeleteTracks(scope, subject.title || "Unknown title")), true)} />
      ) : tag != null ? (
        <Item icon={<Icon name="trash" size={18} color={colors.error} />} text="Delete tag" danger
          onPress={() => choose(() => confirmDeleteTag(tag), true)} />
      ) : null}
    </Animated.View>
  );
}

/**
 * The other devices that have the files: the first one and how many more,
 * which a tap lists in full.
 */
function Sources({ names }: { names: string[] }) {
  const rowStyles = usePopupMenuStyles();
  const styles = useStyles();
  const colors = useColors();
  const [all, setAll] = useState(false);
  const others = names.length - 1;
  const text = names.length === 0 ? "On no other device"
    : all || others === 0 ? `On ${listText(names)}`
    : `On ${names[0]} and ${plural(others, "other")}`;
  return (
    <Pressable
      accessibilityRole={others > 0 && !all ? "button" : "text"}
      disabled={others === 0 || all}
      onPress={() => setAll(true)}
      style={({ pressed }) => [rowStyles.item, styles.sources, pressed && rowStyles.pressed]}
    >
      <View style={rowStyles.icon}>
        <SharedIcon name="devices" size={18} color={colors.muted} />
      </View>
      <Text style={[rowStyles.itemText, styles.counting]}>{text}</Text>
      {others > 0 && !all ? <SharedIcon name="chevronDown" size={14} color={colors.muted} /> : null}
    </Pressable>
  );
}

/**
 * The tags. A track's are checked, and a tap checks or unchecks one; an
 * album's are not known, and a tap adds the album to one (checked since).
 * The menu stays open.
 */
function Tags({
  subject,
  app,
  onBack,
  onNew,
}: {
  subject: MenuSubject;
  app: AppDto | null;
  /** `null`: the title is not a back button. */
  onBack: (() => void) | null;
  onNew: () => void;
}) {
  const rowStyles = usePopupMenuStyles();
  const styles = useStyles();
  const colors = useColors();
  const tags = app?.tags.tags ?? [];
  // The album was added to these, while the menu is open.
  const [added, setAdded] = useState<ReadonlySet<string>>(new Set());
  // A track's tags, once they are loaded for it; an album's, those it was added to.
  const checked = subject.kind === "album" ? added
    : app?.trackTags.trackId === subject.id ? new Set(app.trackTags.tagIds) : null;
  const pick = (tagId: string) => {
    void Haptics.selectionAsync().catch(() => {});
    if (subject.kind === "track") {
      act(() => tapeMobileClient.toggleTrackTag(subject.id, tagId));
    } else if (!added.has(tagId)) {
      setAdded(new Set([...added, tagId]));
      act(() => tapeMobileClient.addAlbumsToTag(tagId, [subject.id]));
    }
  };
  return (
    <Animated.View entering={FadeIn.duration(140)} style={styles.page}>
      <Back
        title={subject.kind === "track" ? "Tags" : "Add to tag"}
        onBack={onBack}
        trailing={checked == null ? <ActivityIndicator size="small" color={colors.muted} /> : null}
      />
      <Separator />
      <ScrollView keyboardShouldPersistTaps="handled" style={styles.list}>
        {tags.length === 0 ? <Text style={styles.empty}>No tags yet.</Text> : null}
        {tags.map((tag) => {
          const on = checked?.has(tag.id) ?? false;
          return (
            <Pressable
              key={tag.id}
              accessibilityRole="checkbox"
              accessibilityLabel={subject.kind === "track" ? tag.name : `Add to ${tag.name}`}
              accessibilityState={{ checked: on, disabled: checked == null }}
              disabled={checked == null}
              onPress={() => pick(tag.id)}
              style={({ pressed }) => [rowStyles.item, pressed && rowStyles.pressed, checked == null && rowStyles.disabled]}
            >
              <View style={rowStyles.icon}>
                <SharedIcon name="tag" size={18} color={on ? colors.accent : colors.muted} />
              </View>
              <Text numberOfLines={1} style={[rowStyles.itemText, on && styles.on]}>{tag.name}</Text>
              {on ? <SharedIcon name="check" size={16} color={colors.accent} /> : null}
            </Pressable>
          );
        })}
      </ScrollView>
      <Separator />
      <Item icon={<SharedIcon name="plus" size={18} color={colors.accent} />} text="New tag" onPress={onNew} />
    </Animated.View>
  );
}

/**
 * The popup card that creates a tag by name: the same text page as
 * `CatalogMenu`'s New tag, anchored to the button that opened it.
 */
export function NewTagMenu({
  anchor,
  onClose,
  onSubmit,
}: {
  anchor: PopupAnchor | null;
  onClose: () => void;
  onSubmit: (name: string) => void;
}) {
  const [openId, setOpenId] = useState(0);
  const [prevAnchor, setPrevAnchor] = useState<PopupAnchor | null>(null);
  if (anchor !== prevAnchor) {
    setPrevAnchor(anchor);
    if (anchor != null) setOpenId((n) => n + 1);
  }
  const close = () => {
    Keyboard.dismiss();
    onClose();
  };
  return (
    <PopupMenu
      anchor={anchor}
      align="right"
      cardKey={String(openId)}
      onClose={close}
    >
      <TextPage
        title="New tag"
        placeholder="Tag name"
        submitLabel="Create"
        maxLength={MAX_TAG_NAME_CHARS}
        normalize={normalizeTagName}
        onBack={null}
        onSubmit={(name) => {
          close();
          onSubmit(name);
        }}
      />
    </PopupMenu>
  );
}

/** A new tag's name; the tag is made with the track or the album in it. */
function NewTag({ subject, onBack }: { subject: MenuSubject; onBack: () => void }) {
  return (
    <TextPage
      title="New tag"
      placeholder="Tag name"
      submitLabel="Create"
      maxLength={MAX_TAG_NAME_CHARS}
      normalize={normalizeTagName}
      onBack={onBack}
      onSubmit={(name) => {
        // The tag and its first content are made in one command.
        if (subject.kind === "track" || subject.kind === "album") {
          act(() => tapeMobileClient.createTag(name, { kind: subject.kind, id: subject.id }));
        }
        onBack();
      }}
    />
  );
}

/**
 * A page asking for some text: it checks what the core checks (a text too
 * long, counted in characters as the core counts them; an empty name) before
 * it hands the text, as the core takes it, to `onSubmit`.
 */
function TextPage({
  title,
  placeholder,
  submitLabel,
  maxLength,
  normalize,
  onBack,
  onSubmit,
}: {
  title: string;
  placeholder: string;
  submitLabel: string;
  maxLength: number;
  normalize: (text: string) => string;
  onBack: (() => void) | null;
  onSubmit: (text: string) => void;
}) {
  const rowStyles = usePopupMenuStyles();
  const styles = useStyles();
  const colors = useColors();
  const { text, setText, value, problem, tooLong } = useTagText({ maxLength, normalize });
  const blocked = problem != null;
  const submit = () => {
    if (!blocked) onSubmit(value);
  };
  return (
    <Animated.View entering={FadeIn.duration(140)} style={styles.page}>
      <Back title={title} onBack={onBack} />
      <Separator />
      <ScrollView bounces={false} keyboardShouldPersistTaps="handled" style={styles.list} contentContainerStyle={styles.form}>
        <TextInput
          accessibilityLabel={title}
          autoFocus
          placeholder={placeholder}
          placeholderTextColor={colors.faint}
          selectionColor={colors.accent}
          returnKeyType="done"
          submitBehavior="submit"
          value={text}
          onChangeText={setText}
          onSubmitEditing={submit}
          style={styles.input}
        />
        {tooLong ? <Text accessibilityRole="alert" style={styles.problem}>{problem}</Text> : null}
        <Pressable
          accessibilityRole="button"
          accessibilityState={{ disabled: blocked }}
          disabled={blocked}
          onPress={submit}
          style={({ pressed }) => [styles.create, pressed && styles.pressedButton, blocked && rowStyles.disabled]}
        >
          <Text style={styles.createText}>{submitLabel}</Text>
        </Pressable>
      </ScrollView>
    </Animated.View>
  );
}

/** "…": the actions of what the page shows. */
export function MoreButton({ label, onPress }: { label: string; onPress: (event: GestureResponderEvent) => void }) {
  const colors = useColors();
  const rowStyles = usePopupMenuStyles();
  const styles = useStyles();
  return (
    <Pressable
      accessibilityRole="button"
      accessibilityLabel={label}
      hitSlop={6}
      onPress={onPress}
      style={({ pressed }) => [styles.more, pressed && rowStyles.pressed]}
    >
      <Svg width={20} height={20} viewBox="0 0 16 16">
        {[3.5, 8, 12.5].map((cx) => (
          <Circle key={cx} cx={cx} cy={8} r={1.3} fill={colors.text} />
        ))}
      </Svg>
    </Pressable>
  );
}

/** A page's title, after the button back to the actions. */
/** A page's title, a button back to the page before; only a title when `onBack` is `null`. */
function Back({ title, onBack, trailing }: { title: string; onBack: (() => void) | null; trailing?: React.ReactNode }) {
  const rowStyles = usePopupMenuStyles();
  const styles = useStyles();
  if (onBack == null) {
    return (
      <View style={styles.back}>
        <Text accessibilityRole="header" style={[rowStyles.itemText, styles.backTitle]}>{title}</Text>
        {trailing}
      </View>
    );
  }
  return (
    <Pressable
      accessibilityRole="button"
      accessibilityLabel={`Back from ${title}`}
      onPress={onBack}
      style={({ pressed }) => [styles.back, pressed && rowStyles.pressed]}
    >
      <View style={rowStyles.icon}>
        <SharedIcon name="chevronLeft" size={18} />
      </View>
      <Text accessibilityRole="header" style={[rowStyles.itemText, styles.backTitle]}>{title}</Text>
      {trailing}
    </Pressable>
  );
}

const useStyles = makeStyles((colors) => ({
  page: { flexShrink: 1 },
  heading: { alignItems: "center", flexDirection: "row", gap: 12, paddingLeft: 14, paddingRight: 16, paddingTop: 8, paddingBottom: 10 },
  cover: { alignItems: "center", backgroundColor: colors.raised, borderRadius: 7, height: COVER_SIZE, justifyContent: "center", overflow: "hidden", width: COVER_SIZE },
  artistCover: { borderRadius: COVER_SIZE / 2 },
  headingText: { flex: 1, gap: 2, minWidth: 0 },
  title: { color: colors.text, fontSize: 16, fontWeight: "600" },
  subtitle: { color: colors.muted, fontSize: 13 },
  list: { flexGrow: 0, flexShrink: 1 },
  empty: { color: colors.muted, fontSize: 14, paddingHorizontal: 14, paddingVertical: 10 },
  back: { alignItems: "center", flexDirection: "row", gap: 14, minHeight: 46, paddingHorizontal: 16 },
  backTitle: { fontWeight: "600" },
  on: { color: colors.accent },
  counting: { color: colors.muted },
  // The full list wraps over lines.
  sources: { paddingVertical: 13 },
  form: { gap: 10, paddingHorizontal: 14, paddingVertical: 8 },
  input: {
    backgroundColor: colors.background,
    borderColor: colors.lineStrong,
    borderRadius: 8,
    borderWidth: StyleSheet.hairlineWidth,
    color: colors.text,
    fontSize: 15,
    minHeight: 40,
    paddingHorizontal: 10,
  },
  // A round 36 button, as the header's sort button, its rim on the gutter.
  more: { alignItems: "center", borderRadius: 18, height: 36, justifyContent: "center", marginRight: 10, width: 36 },
  problem: { color: colors.error, fontSize: 12 },
  create: { alignItems: "center", backgroundColor: colors.accent, borderRadius: 8, justifyContent: "center", minHeight: 40 },
  pressedButton: { opacity: 0.8 },
  createText: { color: colors.onAccent, fontSize: 15, fontWeight: "600" },
}));
