import { BlurView } from "expo-blur";
import * as Haptics from "expo-haptics";
import React, { useCallback, useEffect, useRef, useState } from "react";
import {
  ActivityIndicator,
  Keyboard,
  Modal,
  Platform,
  Pressable,
  ScrollView,
  StyleSheet,
  useWindowDimensions,
  View,
  type GestureResponderEvent,
} from "react-native";
import Animated, {
  Easing,
  FadeIn,
  LinearTransition,
  useAnimatedProps,
  useAnimatedStyle,
  useSharedValue,
  withSpring,
  withTiming,
} from "react-native-reanimated";
import { useSafeAreaInsets } from "react-native-safe-area-context";
import { scheduleOnRN } from "react-native-worklets";

import type { CatalogPageTarget } from "./CatalogPage";
import { act, Icon } from "./Downloads";
import { useKeyboardHeight } from "./Sheet";
import SharedIcon from "./SharedIcon";
import { Text, TextInput } from "./Text";
import { fonts, makeStyles, useColors } from "./theme";
import { Image } from "expo-image";
import Svg, { Circle } from "react-native-svg";

import { tagScope, tapeMobileClient, type Scope } from "@/src/tape/client";
import { confirmRemoval, formatBytes, requestDownload, tracksText } from "@/src/tape/downloads";
import { plural } from "@/src/tape/format";
import {
  confirmDeleteTag,
  MAX_TAG_DESCRIPTION_CHARS,
  MAX_TAG_NAME_CHARS,
  normalizeTagDescription,
  normalizeTagName,
  useTagText,
} from "@/src/tape/tags";
import type { AppDto, DownloadPlanDto, RemovalPlanDto, SearchTrackDto, TagSummaryDto, TrackRowDto } from "@/src/tape/types";
import { errorMessage, imageUri, useApp } from "@/src/tape/useAppSnapshot";

/** What a menu is about: a track, or an album. */
export type MenuSubject =
  | {
      kind: "track";
      id: string;
      title: string;
      artist: string;
      /** Empty when the row does not say (a search result). */
      album: string;
      albumId: string | null;
      artistId: string | null;
      artworkPath: string | null;
    }
  | { kind: "album"; id: string; title: string; artist: string; artworkPath: string | null }
  | { kind: "tag"; id: string; title: string; trackCount: number; artworkPath: string | null }
  /** An artist's files only: the core queues no artist and tags none. */
  | { kind: "artist"; id: string; title: string; albumCount: number; artworkPath: null };

/**
 * A menu, where the long press was. `start: "tags"` opens it on its tags
 * (the player's tag button): going back from them closes it.
 */
export type MenuTarget = { subject: MenuSubject; x: number; y: number; start?: "tags" };

/** The menu target of a long press on `subject`. */
export function menuAt(subject: MenuSubject, event: GestureResponderEvent): MenuTarget {
  return { subject, x: event.nativeEvent.pageX, y: event.nativeEvent.pageY };
}

/** The menu subject of a track row, or of a track found by a search. */
export function trackSubject(track: TrackRowDto | SearchTrackDto): MenuSubject {
  return {
    kind: "track",
    id: track.id,
    title: track.title,
    artist: track.artist,
    album: "album" in track ? track.album : "",
    albumId: track.albumId,
    artistId: track.artistId,
    artworkPath: track.artworkPath,
  };
}

/** The menu subject of an album. */
export function albumSubject(id: string, title: string, artist: string, artworkPath: string | null): MenuSubject {
  return { kind: "album", id, title, artist, artworkPath };
}

/** The menu subject of a tag. */
export function tagSubject(tag: TagSummaryDto): MenuSubject {
  return { kind: "tag", id: tag.id, title: tag.name, trackCount: tag.files.tracks, artworkPath: tag.imageUri };
}

/** The menu subject of an artist. */
export function artistSubject(id: string, name: string, albumCount: number): MenuSubject {
  return { kind: "artist", id, title: name, albumCount, artworkPath: null };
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

const MENU_WIDTH = 300;
/** The room the menu keeps from the screen's edges and from the finger. */
const MARGIN = 12;
/** Minimum vertical space a text-input page needs before lifting above the keyboard. */
const MIN_FORM_HEIGHT = 260;
const CLOSE_MS = 120;
/** How much the app behind the menu is blurred (iOS). */
const BLUR = 20;

/** The blur's strength follows the menu in and out: iOS draws no blur under a parent made see-through. */
const AnimatedBlurView = Animated.createAnimatedComponent(BlurView);

/** The menu's pages: its actions, the tags, a new tag's name; a tag's new name and description. */
type Page = "actions" | "tags" | "newTag" | "rename" | "description";

/**
 * The menu of a track or an album, opened by a long press: it comes out of
 * the finger like a right-click menu, with a tap of the haptics, over the app
 * blurred. Play next and Add to queue (while there is a queue), its tags, a track's album and artist;
 * then what its files allow: download what is missing, remove what is here.
 * Tags are a page of the menu: a tap checks or unchecks a track's tag, or
 * adds an album to a tag; a new tag can be made there.
 *
 * `onOpen` opens an album or artist page; `page` is the page the subject is
 * listed on, whose own "Go to" is left out.
 */
export function CatalogMenu({
  target,
  page,
  onOpen,
  onClose,
}: {
  target: MenuTarget | null;
  page?: { kind: "album" | "artist"; id: string } | null;
  onOpen: (page: CatalogPageTarget) => void;
  onClose: () => void;
}) {
  // The menu shown: it stays while it fades out after `target` is gone.
  const [shown, setShown] = useState(target);
  // The page of the menu shown; a new menu starts on its actions.
  const [view, setView] = useState<Page>("actions");
  if (target != null && target !== shown) {
    setShown(target);
    setView(target.start ?? "actions");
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
    <Modal
      transparent
      animationType="none"
      statusBarTranslucent
      navigationBarTranslucent
      visible={shown != null}
      onRequestClose={back}
      onDismiss={Platform.OS === "ios" ? runAfter : undefined}
    >
      {shown != null ? (
        <MenuCard
          key={`${shown.subject.kind}:${shown.subject.id}:${shown.x}:${shown.y}`}
          target={shown}
          closing={target == null}
          onGone={dismissed}
          onClose={onClose}
          page={page ?? null}
          view={view}
          onView={setView}
          choose={choose}
          onOpen={onOpen}
        />
      ) : null}
    </Modal>
  );
}

/** The card, placed by the finger, over the app blurred and dimmed. */
function MenuCard({
  target,
  closing,
  onGone,
  onClose,
  page,
  view,
  onView: setView,
  choose,
  onOpen,
}: {
  target: MenuTarget;
  closing: boolean;
  onGone: () => void;
  onClose: () => void;
  page: { kind: "album" | "artist"; id: string } | null;
  view: Page;
  onView: (view: Page) => void;
  choose: (action: () => void, whenGone?: boolean) => void;
  onOpen: (page: CatalogPageTarget) => void;
}) {
  const styles = useStyles();
  const colors = useColors();
  const app = useApp();
  const subject = target.subject;
  // Counted once as the menu opens, not again on each return to its actions.
  const counted = usePlans(subject);
  const window = useWindowDimensions();
  const insets = useSafeAreaInsets();
  const keyboard = useKeyboardHeight();

  // Decide the vertical side once on mount from the finger's position: the
  // menu is shorter than half the screen, so there is room below in the top
  // half and above in the bottom half. Anchoring via flex alignment avoids
  // measuring height first, so the card opens in place without jumping.
  const top0 = insets.top + MARGIN;
  const bottom0 = window.height - Math.max(insets.bottom, keyboard) - MARGIN;
  const available = Math.max(0, bottom0 - top0);
  const [under] = useState(() => target.y <= (top0 + bottom0) / 2);

  // If a text page opens the keyboard while the card is below the finger and
  // leaves too little room underneath, lift the card to sit above the keyboard.
  const liftForKeyboard = under && keyboard > 0 && bottom0 - (target.y + MARGIN) < MIN_FORM_HEIGHT;
  const alignBottom = !under || liftForKeyboard;
  const paddingTop = alignBottom ? 0 : Math.max(0, Math.min(available, target.y + MARGIN - top0));
  const paddingBottom = under ? 0 : Math.max(0, Math.min(available, bottom0 - (target.y - MARGIN)));
  const maxHeight = Math.max(0, available - paddingTop - paddingBottom);

  const right = target.x + MENU_WIDTH + MARGIN <= window.width;
  const left = right
    ? Math.max(MARGIN, target.x)
    : Math.max(MARGIN, Math.min(target.x - MENU_WIDTH, window.width - MENU_WIDTH - MARGIN));
  const originX = Math.round((Math.max(0, Math.min(MENU_WIDTH, target.x - left)) / MENU_WIDTH) * 100);

  const progress = useSharedValue(0);
  // Called once the menu is out; its latest, so that a render meanwhile does
  // not restart the animation.
  const gone = useRef(onGone);
  useEffect(() => {
    gone.current = onGone;
  });
  const finish = useCallback(() => gone.current(), []);
  useEffect(() => {
    if (closing) {
      progress.set(
        withTiming(0, { duration: CLOSE_MS, easing: Easing.in(Easing.quad) }, (finished) => {
          "worklet";
          if (finished) scheduleOnRN(finish);
        }),
      );
    } else {
      progress.set(withSpring(1, { damping: 22, stiffness: 320, mass: 0.7 }));
    }
  }, [closing, progress, finish]);

  const scrimStyle = useAnimatedStyle(() => ({ opacity: Math.min(progress.get(), 1) }));
  const blurProps = useAnimatedProps(() => ({ intensity: Math.min(progress.get(), 1) * BLUR }));
  const cardStyle = useAnimatedStyle(() => ({
    opacity: Math.min(progress.get() * 1.5, 1),
    transform: [{ scale: 0.85 + 0.15 * progress.get() }],
  }));

  return (
    <View style={StyleSheet.absoluteFill}>
      {Platform.OS === "ios" ? (
        <AnimatedBlurView animatedProps={blurProps} tint={colors.scheme} style={StyleSheet.absoluteFill} />
      ) : null}
      <Animated.View style={[StyleSheet.absoluteFill, scrimStyle]}>
        <Pressable
          accessibilityRole="button"
          accessibilityLabel="Close menu"
          style={[StyleSheet.absoluteFill, styles.scrim]}
          onPress={() => {
            Keyboard.dismiss();
            onClose();
          }}
        />
      </Animated.View>
      <View
        pointerEvents="box-none"
        style={[
          styles.slot,
          {
            top: top0,
            left,
            height: available,
            paddingTop,
            paddingBottom,
            justifyContent: alignBottom ? "flex-end" : "flex-start",
          },
        ]}
      >
        <Animated.View
          accessibilityViewIsModal
          layout={LinearTransition.duration(180)}
          style={[
            styles.card,
            { maxHeight, transformOrigin: `${originX}% ${alignBottom ? "100%" : "0%"}` },
            cardStyle,
          ]}
        >
          {view === "actions" ? (
            <Actions subject={subject} app={app} counted={counted} page={page} choose={choose} onOpen={onOpen} onPage={setView} onTags={() => {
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
          ) : view === "newTag" ? (
            <NewTag subject={subject} onBack={() => setView("tags")} />
          ) : (
            <TagText subject={subject} app={app} field={view} onBack={() => setView("actions")} onDone={onClose} />
          )}
        </Animated.View>
      </View>
    </View>
  );
}

function Actions({
  subject,
  app,
  counted,
  page,
  choose,
  onOpen,
  onPage,
  onTags,
}: {
  subject: MenuSubject;
  app: AppDto | null;
  /** What its files are on this phone, `null` while they are counted. */
  counted: { plans: Plans | null; failure: string | null };
  page: { kind: "album" | "artist"; id: string } | null;
  choose: (action: () => void, whenGone?: boolean) => void;
  onOpen: (page: CatalogPageTarget) => void;
  /** Turns the menu to one of its pages: a tag's name or description. */
  onPage: (page: Page) => void;
  onTags: () => void;
}) {
  const styles = useStyles();
  const colors = useColors();
  const { plans, failure } = counted;
  const local = plans != null && isLocal(plans.removal);
  // Something plays: the queue is there to add to.
  const canQueue = local && (app?.tracklist.totalCount ?? 0) > 0;
  const scope = subjectScope(subject);
  const queueKind = subject.kind === "artist" ? null : subject.kind;
  const queue = (next: boolean) => () => {
    if (queueKind != null) act(() => tapeMobileClient.queueSource(queueKind, subject.id, next));
  };
  const detail =
    subject.kind === "tag" ? plural(subject.trackCount, "track")
      : subject.kind === "artist" ? plural(subject.albumCount, "album")
      : [subject.artist, subject.kind === "track" ? subject.album : ""].filter(Boolean).join(" · ") || "Unknown artist";
  // The tag as it is now: renamed, or kept, since the long press.
  const tag = subject.kind === "tag" ? app?.tags.tags.find((known) => known.id === subject.id) : undefined;

  return (
    <Animated.View entering={FadeIn.duration(140)} style={styles.page}>
      <ScrollView bounces={false} style={styles.list}>
        {/* What the menu is about: the screen behind it is blurred. */}
        <View style={styles.heading}>
          {subject.artworkPath ? (
            <Image source={{ uri: imageUri(subject.artworkPath) }} style={styles.cover} />
          ) : (
            <View style={styles.cover}>
              <SharedIcon name="music" size={20} color={colors.faint} />
            </View>
          )}
          <View style={styles.headingText}>
            <Text numberOfLines={2} style={styles.title}>{subject.title || "Unknown title"}</Text>
            <Text numberOfLines={1} style={styles.subtitle}>{detail}</Text>
          </View>
        </View>
        {queueKind != null ? (
          <>
            <View style={styles.separator} />
            <Item icon={<SharedIcon name="next" size={18} />} text="Play next" disabled={!canQueue} onPress={() => choose(queue(true))} />
            {/* With no queue, adding to it is playing next: only Play next shows. */}
            {(app?.tracklist.queueLen ?? 0) > 0 ? (
              <Item icon={<SharedIcon name="music" size={18} />} text="Add to queue" disabled={!canQueue} onPress={() => choose(queue(false))} />
            ) : null}
          </>
        ) : null}
        {/* An artist has only its files. */}
        {subject.kind !== "artist" ? <View style={styles.separator} /> : null}
        {subject.kind === "track" || subject.kind === "album" ? (
          <Item icon={<SharedIcon name="tag" size={18} />} text="Tags" trailing={<SharedIcon name="chevron" size={14} color={colors.muted} />} onPress={onTags} />
        ) : null}
        {tag != null ? (
          <>
            {/* The whole library is kept: a tag's choice would change nothing. */}
            {!app?.autoDownloadLibrary ? (
              <Item
                icon={<SharedIcon name={tag.autoDownload ? "close" : "download"} size={18} />}
                text={tag.autoDownload ? "Stop keeping on this phone" : "Keep on this phone"}
                onPress={() => choose(() => act(() => tapeMobileClient.setAutoDownloadTag(tag.id, !tag.autoDownload)))}
              />
            ) : null}
            <Item icon={<SharedIcon name="tag" size={18} />} text="Rename" trailing={<SharedIcon name="chevron" size={14} color={colors.muted} />} onPress={() => onPage("rename")} />
            <Item icon={<SharedIcon name="tag" size={18} />} text="Edit description" trailing={<SharedIcon name="chevron" size={14} color={colors.muted} />} onPress={() => onPage("description")} />
            <Item icon={<Icon name="trash" size={18} color={colors.error} />} text="Delete tag" danger
              onPress={() => choose(() => confirmDeleteTag(tag), true)} />
          </>
        ) : null}
        {subject.kind === "track" && subject.albumId != null && !(page?.kind === "album" && page.id === subject.albumId) ? (
          <Item icon={<SharedIcon name="library" size={18} />} text="Go to album"
            onPress={() => choose(() => onOpen({ kind: "album", id: subject.albumId!, title: subject.album, highlightTrackId: subject.id }))} />
        ) : null}
        {subject.kind === "track" && subject.artistId != null && !(page?.kind === "artist" && page.id === subject.artistId) ? (
          <Item icon={<SharedIcon name="person" size={18} />} text="Go to artist"
            onPress={() => choose(() => onOpen({ kind: "artist", id: subject.artistId!, title: subject.artist }))} />
        ) : null}
        <View style={styles.separator} />
        {failure != null ? (
          <Text style={[styles.empty, styles.danger]}>{failure}</Text>
        ) : plans == null ? (
          <View style={styles.item}>
            <ActivityIndicator size="small" color={colors.muted} />
            <Text style={[styles.itemText, styles.counting]}>Counting the files…</Text>
          </View>
        ) : (
          <>
            {plans.download.tracks > 0 ? (
              <Item
                icon={<SharedIcon name="download" size={18} />}
                text={subject.kind === "track" ? "Download" : `Download ${tracksText(plans.download.tracks)}`}
                trailing={<Text style={styles.size}>{formatBytes(plans.download.bytes)}</Text>}
                onPress={() => choose(() => act(() => requestDownload(scope)), true)}
              />
            ) : null}
            {local ? (
              <Item icon={<Icon name="trash" size={18} color={colors.error} />} text="Remove from this phone" danger
                trailing={plans.removal.tracks > 0 ? <Text style={styles.size}>{formatBytes(plans.removal.bytes)}</Text> : undefined}
                onPress={() => choose(() => act(() => confirmRemoval(scope, subject.title)), true)} />
            ) : null}
          </>
        )}
      </ScrollView>
    </Animated.View>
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
      act(() => tapeMobileClient.addAlbumToTag(tagId, subject.id));
    }
  };
  return (
    <Animated.View entering={FadeIn.duration(140)} style={styles.page}>
      <Back
        title={subject.kind === "track" ? "Tags" : "Add to tag"}
        onBack={onBack}
        trailing={checked == null ? <ActivityIndicator size="small" color={colors.muted} /> : null}
      />
      <View style={styles.separator} />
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
              style={({ pressed }) => [styles.item, pressed && styles.pressed, checked == null && styles.disabled]}
            >
              <View style={styles.icon}>
                <SharedIcon name="tag" size={18} color={on ? colors.accent : colors.muted} />
              </View>
              <Text numberOfLines={1} style={[styles.itemText, on && styles.on]}>{tag.name}</Text>
              {on ? <SharedIcon name="check" size={16} color={colors.accent} /> : null}
            </Pressable>
          );
        })}
      </ScrollView>
      <View style={styles.separator} />
      <Item icon={<SharedIcon name="plus" size={18} color={colors.accent} />} text="New tag" onPress={onNew} />
    </Animated.View>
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

/** A tag's new name, or its description (empty removes it); the menu closes once it is set. */
function TagText({
  subject,
  app,
  field,
  onBack,
  onDone,
}: {
  subject: MenuSubject;
  app: AppDto | null;
  field: "rename" | "description";
  onBack: () => void;
  onDone: () => void;
}) {
  const tag = subject.kind === "tag" ? app?.tags.tags.find((known) => known.id === subject.id) : undefined;
  if (tag == null) return null;
  return field === "rename" ? (
    <TextPage
      title="Rename tag"
      placeholder="Tag name"
      initialValue={tag.name}
      submitLabel="Rename"
      maxLength={MAX_TAG_NAME_CHARS}
      normalize={normalizeTagName}
      onBack={onBack}
      onSubmit={(name) => {
        if (name !== tag.name) act(() => tapeMobileClient.renameTag(tag.id, name));
        onDone();
      }}
    />
  ) : (
    <TextPage
      title="Description"
      placeholder="Add a description"
      initialValue={tag.description ?? ""}
      submitLabel="Save"
      multiline
      allowEmpty
      maxLength={MAX_TAG_DESCRIPTION_CHARS}
      normalize={normalizeTagDescription}
      onBack={onBack}
      onSubmit={(description) => {
        act(() => tapeMobileClient.setTagDescription(tag.id, description === "" ? null : description));
        onDone();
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
  initialValue = "",
  submitLabel,
  multiline = false,
  allowEmpty = false,
  maxLength,
  normalize,
  onBack,
  onSubmit,
}: {
  title: string;
  placeholder: string;
  initialValue?: string;
  submitLabel: string;
  multiline?: boolean;
  allowEmpty?: boolean;
  maxLength: number;
  normalize: (text: string) => string;
  onBack: () => void;
  onSubmit: (text: string) => void;
}) {
  const styles = useStyles();
  const colors = useColors();
  const { text, setText, value, problem, tooLong } = useTagText({ initialValue, maxLength, normalize, allowEmpty });
  const blocked = problem != null;
  const submit = () => {
    if (!blocked) onSubmit(value);
  };
  return (
    <Animated.View entering={FadeIn.duration(140)} style={styles.page}>
      <Back title={title} onBack={onBack} />
      <View style={styles.separator} />
      <ScrollView bounces={false} keyboardShouldPersistTaps="handled" style={styles.list} contentContainerStyle={styles.form}>
        <TextInput
          accessibilityLabel={title}
          autoFocus
          multiline={multiline}
          placeholder={placeholder}
          placeholderTextColor={colors.faint}
          selectionColor={colors.accent}
          returnKeyType={multiline ? "default" : "done"}
          submitBehavior={multiline ? "newline" : "submit"}
          value={text}
          onChangeText={setText}
          onSubmitEditing={multiline ? undefined : submit}
          style={[styles.input, multiline && styles.multiline]}
        />
        {tooLong ? <Text accessibilityRole="alert" style={styles.problem}>{problem}</Text> : null}
        <Pressable
          accessibilityRole="button"
          accessibilityState={{ disabled: blocked }}
          disabled={blocked}
          onPress={submit}
          style={({ pressed }) => [styles.create, pressed && styles.pressedButton, blocked && styles.disabled]}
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
  const styles = useStyles();
  return (
    <Pressable
      accessibilityRole="button"
      accessibilityLabel={label}
      hitSlop={6}
      onPress={onPress}
      style={({ pressed }) => [styles.more, pressed && styles.pressed]}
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
  const styles = useStyles();
  if (onBack == null) {
    return (
      <View style={styles.back}>
        <Text accessibilityRole="header" style={[styles.itemText, styles.backTitle]}>{title}</Text>
        {trailing}
      </View>
    );
  }
  return (
    <Pressable
      accessibilityRole="button"
      accessibilityLabel={`Back from ${title}`}
      onPress={onBack}
      style={({ pressed }) => [styles.back, pressed && styles.pressed]}
    >
      <View style={styles.icon}>
        <SharedIcon name="chevronLeft" size={18} />
      </View>
      <Text accessibilityRole="header" style={[styles.itemText, styles.backTitle]}>{title}</Text>
      {trailing}
    </Pressable>
  );
}

function Item({
  icon,
  text,
  trailing,
  danger = false,
  disabled = false,
  onPress,
}: {
  icon: React.ReactNode;
  text: string;
  trailing?: React.ReactNode;
  danger?: boolean;
  disabled?: boolean;
  onPress: () => void;
}) {
  const styles = useStyles();
  return (
    <Pressable
      accessibilityRole="menuitem"
      accessibilityState={{ disabled }}
      disabled={disabled}
      onPress={onPress}
      style={({ pressed }) => [styles.item, pressed && styles.pressed, disabled && styles.disabled]}
    >
      <View style={styles.icon}>{icon}</View>
      <Text style={[styles.itemText, danger && styles.danger]}>{text}</Text>
      {trailing}
    </Pressable>
  );
}

const useStyles = makeStyles((colors) => ({
  // Light over the blur on iOS; the theme's own on Android, which has no blur.
  scrim: {
    backgroundColor: Platform.OS !== "ios" ? colors.scrim
      : colors.scheme === "dark" ? "rgba(0, 0, 0, 0.3)" : "rgba(26, 20, 16, 0.1)",
  },
  slot: {
    position: "absolute",
    width: MENU_WIDTH,
  },
  card: {
    width: MENU_WIDTH,
    flexShrink: 1,
    paddingVertical: 6,
    borderRadius: 14,
    borderWidth: StyleSheet.hairlineWidth,
    borderColor: colors.lineStrong,
    backgroundColor: colors.surface,
    overflow: "hidden",
    shadowColor: "#000",
    shadowOpacity: colors.scheme === "dark" ? 0.5 : 0.18,
    shadowRadius: 24,
    shadowOffset: { width: 0, height: 10 },
    elevation: 12,
  },
  page: { flexShrink: 1 },
  heading: { alignItems: "center", flexDirection: "row", gap: 12, paddingHorizontal: 14, paddingTop: 8, paddingBottom: 10 },
  cover: { alignItems: "center", backgroundColor: colors.raised, borderRadius: 6, height: 48, justifyContent: "center", width: 48 },
  headingText: { flex: 1, gap: 2, minWidth: 0 },
  title: { color: colors.text, fontSize: 16, fontWeight: "600" },
  subtitle: { color: colors.muted, fontSize: 13 },
  separator: { backgroundColor: colors.line, height: StyleSheet.hairlineWidth, marginVertical: 4 },
  list: { flexGrow: 0, flexShrink: 1 },
  empty: { color: colors.muted, fontSize: 14, paddingHorizontal: 14, paddingVertical: 10 },
  item: { alignItems: "center", flexDirection: "row", gap: 14, minHeight: 50, paddingHorizontal: 16 },
  back: { alignItems: "center", flexDirection: "row", gap: 14, minHeight: 46, paddingHorizontal: 16 },
  backTitle: { fontWeight: "600" },
  pressed: { backgroundColor: colors.active },
  disabled: { opacity: 0.4 },
  icon: { alignItems: "center", width: 20 },
  itemText: { color: colors.text, flex: 1, fontSize: 16 },
  on: { color: colors.accent },
  danger: { color: colors.error },
  counting: { color: colors.muted },
  size: { color: colors.muted, fontFamily: fonts.mono, fontSize: 13 },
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
  more: { alignItems: "center", height: 36, justifyContent: "center", marginRight: 10, width: 36 },
  multiline: { minHeight: 96, paddingTop: 10, textAlignVertical: "top" },
  problem: { color: colors.error, fontSize: 12 },
  create: { alignItems: "center", backgroundColor: colors.accent, borderRadius: 8, justifyContent: "center", minHeight: 40 },
  pressedButton: { opacity: 0.8 },
  createText: { color: colors.onAccent, fontSize: 15, fontWeight: "600" },
}));
