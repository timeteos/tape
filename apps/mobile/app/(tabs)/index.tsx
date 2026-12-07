import { useCallback, useRef, useState, type ComponentRef, type Ref } from "react";
import { ActivityIndicator, Image, Pressable, ScrollView, View } from "react-native";
import { Text } from "@/src/components/Text";
import { useRouter } from "expo-router";

import { albumSubject, CatalogMenu, menuAt, type MenuTarget } from "@/src/components/CatalogMenu";
import { DownloadsButton } from "@/src/components/Downloads";
import ScreenHeader from "@/src/components/ScreenHeader";
import SharedIcon from "@/src/components/SharedIcon";
import { opener } from "@/src/navigation/navigation";
import TabStack from "@/src/navigation/TabStack";
import { tapeMobileClient } from "@/src/tape/client";
import { plural, timeAgo } from "@/src/tape/format";
import type {
  ArtworkDto,
  DatedAlbumDto,
  HomeDto,
  PlayedDto,
  TagSummaryDto,
} from "@/src/tape/types";
import { artworkUri } from "@/src/tape/artwork";
import { errorMessage, refresh, useSnapshotError, useSnapshotValue } from "@/src/tape/useAppSnapshot";
import { fonts, makeStyles, useColors } from "@/src/components/theme";

const open = opener("home");

const CARD_WIDTH = 144;
const CARD_GAP = 12;
const GUTTER = 16;
/** A tag tile's thumbnail. */
const TILE_THUMB = 40;
/** The tag tiles shown, two per line. */
const MAX_TAGS = 6;

/** What a card is about: where a tap goes and what its play button plays. */
type Subject =
  | { kind: "album"; id: string; title: string }
  | { kind: "artist"; id: string; title: string }
  | { kind: "tag"; id: string; title: string };

type CardData = {
  key: string;
  subject: Subject;
  title: string;
  subtitle: string;
  /** Under the subtitle: how long ago, for the sections that have a date. */
  caption: string | null;
  artwork: ArtworkDto | null;
  /** The play button plays nothing when none of the tracks is on this phone. */
  playable: boolean;
};

export default function HomeScreen() {
  const colors = useColors();
  const styles = useStyles();
  const router = useRouter();
  const mode = useSnapshotValue(state => state?.state);
  const ready = mode === "home";
  const readError = useSnapshotError();
  const lastError = useSnapshotValue(state => state?.state === "home" ? state.app.status.lastError : null);
  // Keep Home visible under a detail page and while its next view loads.
  const [lastHome, setLastHome] = useState<HomeDto | null>(null);
  const data = useSnapshotValue(state => state?.state === "home" ? state.app.library.data : null);
  const fresh = data?.kind === "home" ? data : null;
  if (fresh != null && fresh !== lastHome) setLastHome(fresh);
  if (!ready && lastHome != null) setLastHome(null);
  const home = fresh ?? lastHome;

  const [menu, setMenu] = useState<MenuTarget | null>(null);
  const [error, setError] = useState<string | null>(null);
  const openSubject = useCallback((subject: Subject) => {
    setError(null);
    open({ kind: subject.kind, id: subject.id }, subject.title);
  }, []);
  const play = useCallback((subject: Subject) => {
    setError(null);
    tapeMobileClient
      .playCollection(subject.kind, subject.id, false)
      .catch((failure) => setError(errorMessage(failure)));
  }, []);

  const openSettings = useCallback(() => router.push("/settings"), [router]);
  const sections = useRef<ComponentRef<typeof ScrollView>>(null);

  const shownError = error ?? lastError ?? readError;
  if (!ready) {
    return (
      <View style={styles.screen}>
        <HomeHeader onSettings={openSettings} />
        <View style={styles.centered}>
          {readError != null ? (
            <>
              <Text accessibilityRole="header" style={styles.heading}>Unable to start Tape</Text>
              <Text accessibilityRole="alert" style={styles.error}>{readError}</Text>
              <Pressable
                accessibilityRole="button"
                accessibilityLabel="Try again"
                onPress={() => void refresh()}
                style={styles.retry}
              >
                <Text style={styles.muted}>Try again</Text>
              </Pressable>
            </>
          ) : mode == null || mode === "loading" ? (
            <ActivityIndicator accessibilityLabel="Loading" color={colors.text} />
          ) : (
            <Text style={styles.muted}>Open a library to see it here.</Text>
          )}
        </View>
      </View>
    );
  }

  const root = (
    <View style={styles.screen}>
      <HomeHeader onSettings={openSettings} />
      {shownError != null ? (
        <Text accessibilityRole="alert" style={[styles.error, styles.banner]}>{shownError}</Text>
      ) : null}
      {home == null ? (
        <View style={styles.centered}>
          {shownError == null ? (
            <ActivityIndicator accessibilityLabel="Loading Home" color={colors.text} />
          ) : null}
        </View>
      ) : home.libraryIsEmpty ? (
        <View style={styles.centered}>
          <SharedIcon name="waveform" size={32} color={colors.faint} />
          <Text accessibilityRole="header" style={styles.heading}>Your library is empty</Text>
          <Text style={styles.muted}>
            Its tracks will appear here as they arrive from other devices.
          </Text>
        </View>
      ) : (
        <HomeSections ref={sections} home={home} onOpen={openSubject} onPlay={play} onMenu={setMenu} />
      )}
      <CatalogMenu
        target={menu}
        onOpen={(...page) => {
          setError(null);
          open(...page);
        }}
        onClose={() => setMenu(null)}
      />
    </View>
  );
  // The pages open over Home, which keeps its scroll for the way back.
  return (
    <TabStack tab="home" root={root} onRootTop={() => sections.current?.scrollTo({ y: 0, animated: true })} />
  );
}

/**
 * Settings is not a tab: it opens from the button at the right of Home's
 * header, after the downloads' button.
 */
function HomeHeader({ onSettings }: { onSettings: () => void }) {
  const styles = useStyles();
  return (
    <ScreenHeader
      title="Home"
      trailing={
        <View style={styles.headerActions}>
          <DownloadsButton />
          <Pressable
            accessibilityRole="button"
            accessibilityLabel="Settings"
            onPress={onSettings}
            style={({ pressed }) => [styles.settingsButton, pressed && styles.pressed]}
          >
            <SharedIcon name="settings" size={22} />
          </Pressable>
        </View>
      }
    />
  );
}

function HomeSections({
  ref,
  home,
  onOpen,
  onPlay,
  onMenu,
}: {
  ref: Ref<ComponentRef<typeof ScrollView>>;
  home: HomeDto;
  onOpen: (subject: Subject) => void;
  onPlay: (subject: Subject) => void;
  /** An album card's long press. */
  onMenu: (menu: MenuTarget) => void;
}) {
  const styles = useStyles();
  const played = home.played.map((item) => playedCard(item));
  const added = home.added.map((item) => datedAlbumCard("added", item));
  const forgotten = home.forgotten.map((item) => datedAlbumCard("forgotten", item));
  const tags = home.tags.slice(0, MAX_TAGS);

  return (
    <ScrollView ref={ref} contentContainerStyle={styles.content}>
      <CardRow title="Recently played" cards={played} onOpen={onOpen} onPlay={onPlay} onMenu={onMenu} />
      <CardRow title="Recently imported" cards={added} onOpen={onOpen} onPlay={onPlay} onMenu={onMenu} />
      <CardRow title="Not played in a while" cards={forgotten} onOpen={onOpen} onPlay={onPlay} onMenu={onMenu} />
      {tags.length > 0 ? (
        <View style={styles.section}>
          <Text accessibilityRole="header" style={styles.sectionTitle}>Recently updated tags</Text>
          <View style={styles.tiles}>
            {tags.map((tag) => (
              <TagTile key={tag.id} tag={tag} onOpen={onOpen} onPlay={onPlay} />
            ))}
          </View>
        </View>
      ) : null}
    </ScrollView>
  );
}

function playedCard({ atMs, item }: PlayedDto): CardData {
  const caption = timeAgo(atMs);
  switch (item.kind) {
    case "album": {
      const { album } = item;
      return {
        key: `album:${album.albumId}`,
        subject: { kind: "album", id: album.albumId, title: album.albumTitle },
        title: album.albumTitle,
        subtitle: album.artistName,
        caption,
        artwork: album.artwork,
        playable: album.files.local > 0,
      };
    }
    case "artist": {
      const { artist } = item;
      return {
        key: `artist:${artist.artistId}`,
        subject: { kind: "artist", id: artist.artistId, title: artist.artistName },
        title: artist.artistName,
        subtitle: "Artist",
        caption,
        artwork: artist.artwork,
        playable: artist.files.local > 0,
      };
    }
    case "tag": {
      const { tag } = item;
      return {
        key: `tag:${tag.id}`,
        subject: { kind: "tag", id: tag.id, title: tag.name },
        title: `#${tag.name}`,
        subtitle: plural(tag.files.tracks, "track"),
        caption,
        artwork: tag.artwork,
        playable: tag.files.local > 0,
      };
    }
  }
}

function datedAlbumCard(section: string, { atMs, album }: DatedAlbumDto): CardData {
  return {
    key: `${section}:${album.albumId}`,
    subject: { kind: "album", id: album.albumId, title: album.albumTitle },
    title: album.albumTitle,
    subtitle: album.artistName,
    caption: timeAgo(atMs),
    artwork: album.artwork,
    playable: album.files.local > 0,
  };
}

/** A section: a title over one row of cards, which scrolls sideways. */
function CardRow({
  title,
  cards,
  onOpen,
  onPlay,
  onMenu,
}: {
  title: string;
  cards: CardData[];
  onOpen: (subject: Subject) => void;
  onPlay: (subject: Subject) => void;
  onMenu: (menu: MenuTarget) => void;
}) {
  const styles = useStyles();
  if (cards.length === 0) return null;
  return (
    <View style={styles.section}>
      <Text accessibilityRole="header" style={styles.sectionTitle}>{title}</Text>
      <ScrollView
        horizontal
        showsHorizontalScrollIndicator={false}
        contentContainerStyle={styles.cards}
        accessibilityLabel={title}
      >
        {cards.map((card) => (
          <Card key={card.key} card={card} onOpen={onOpen} onPlay={onPlay} onMenu={onMenu} />
        ))}
      </ScrollView>
    </View>
  );
}

function Card({
  card,
  onOpen,
  onPlay,
  onMenu,
}: {
  card: CardData;
  onOpen: (subject: Subject) => void;
  onPlay: (subject: Subject) => void;
  onMenu: (menu: MenuTarget) => void;
}) {
  const styles = useStyles();
  const { subject } = card;
  const kind = subject.kind === "album" ? "Album" : subject.kind === "artist" ? "Artist" : "Tag";
  // What the card shows (a tag's # is decoration), as it is read out.
  const name = subject.title || "Unknown";
  return (
    <View style={styles.card}>
      <Pressable
        accessibilityRole="button"
        accessibilityLabel={`${kind} ${name}, ${card.subtitle}${card.caption ? `, ${card.caption}` : ""}`}
        onPress={() => onOpen(subject)}
        // An album's menu; an artist and a tag have none.
        onLongPress={
          subject.kind === "album"
            ? (event) => onMenu(menuAt(albumSubject(subject.id, subject.title, card.subtitle, card.artwork), event))
            : undefined
        }
        style={({ pressed }) => pressed && styles.pressed}
      >
        <Picture card={card} />
        <View style={styles.caption}>
          <Text numberOfLines={1} style={styles.cardTitle}>{card.title || "Unknown"}</Text>
          <Text numberOfLines={1} style={styles.cardSubtitle}>{card.subtitle}</Text>
          {card.caption != null ? (
            <Text numberOfLines={1} style={styles.cardAgo}>{card.caption}</Text>
          ) : null}
        </View>
      </Pressable>
      <PlayButton
        label={`Play ${kind.toLowerCase()} ${name}`}
        disabled={!card.playable}
        onPress={() => onPlay(subject)}
        style={styles.cardPlay}
      />
    </View>
  );
}

function Picture({ card }: { card: CardData }) {
  const colors = useColors();
  const styles = useStyles();
  const uri = artworkUri(card.artwork, CARD_WIDTH);
  if (uri != null) {
    return <Image source={{ uri }} style={styles.picture} />;
  }
  const kind = card.subject.kind;
  return (
    <View style={[styles.picture, styles.emptyPicture]}>
      {kind === "tag" ? (
        <Text style={styles.hash}>#</Text>
      ) : (
        <SharedIcon name={kind === "artist" ? "person" : "waveform"} size={32} color={colors.faint} />
      )}
    </View>
  );
}

function TagTile({
  tag,
  onOpen,
  onPlay,
}: {
  tag: TagSummaryDto;
  onOpen: (subject: Subject) => void;
  onPlay: (subject: Subject) => void;
}) {
  const styles = useStyles();
  const subject: Subject = { kind: "tag", id: tag.id, title: tag.name };
  const tracks = plural(tag.files.tracks, "track");
  const name = tag.name || "Unknown";
  const uri = artworkUri(tag.artwork, TILE_THUMB);
  return (
    <View style={styles.tile}>
      <Pressable
        accessibilityRole="button"
        accessibilityLabel={`Tag ${name}, ${tracks}`}
        onPress={() => onOpen(subject)}
        style={({ pressed }) => [styles.tilePress, pressed && styles.pressed]}
      >
        {uri != null ? (
          <Image source={{ uri }} style={styles.tileThumb} />
        ) : (
          <View style={[styles.tileThumb, styles.emptyPicture]}>
            <Text style={styles.hashSmall}>#</Text>
          </View>
        )}
        <View style={styles.tileText}>
          <Text numberOfLines={1} style={styles.cardTitle}>{name}</Text>
          <Text numberOfLines={1} style={styles.cardSubtitle}>{tracks}</Text>
        </View>
      </Pressable>
      <PlayButton
        label={`Play tag ${name}`}
        disabled={tag.files.local === 0}
        onPress={() => onPlay(subject)}
        style={styles.tilePlay}
      />
    </View>
  );
}

function PlayButton({
  label,
  disabled,
  onPress,
  style,
}: {
  label: string;
  disabled: boolean;
  onPress: () => void;
  style: object;
}) {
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
      style={({ pressed }) => [
        styles.playButton,
        style,
        disabled && styles.disabled,
        pressed && styles.pressed,
      ]}
    >
      <SharedIcon name="play" size={14} color={colors.onAccent} />
    </Pressable>
  );
}

const useStyles = makeStyles((colors) => ({
  screen: { flex: 1, backgroundColor: colors.background },
  centered: { flex: 1, alignItems: "center", justifyContent: "center", gap: 12, padding: 24 },
  headerActions: { alignItems: "center", flexDirection: "row" },
  settingsButton: { alignItems: "center", height: 44, justifyContent: "center", width: 44 },
  content: { paddingVertical: 8, paddingBottom: 24 },
  section: { gap: 10, paddingTop: 16 },
  sectionTitle: {
    color: colors.muted,
    fontSize: 12,
    fontWeight: "600",
    letterSpacing: 0.6,
    paddingHorizontal: GUTTER,
    textTransform: "uppercase",
  },
  cards: { gap: CARD_GAP, paddingHorizontal: GUTTER },
  card: { width: CARD_WIDTH },
  picture: { backgroundColor: colors.raised, borderRadius: 8, height: CARD_WIDTH, width: CARD_WIDTH },
  emptyPicture: {
    alignItems: "center",
    borderColor: colors.line,
    borderWidth: 1,
    justifyContent: "center",
  },
  // A tag without a picture: the desktop's "#", in its mono font.
  hash: { color: colors.faint, fontFamily: fonts.mono, fontSize: 32 },
  hashSmall: { color: colors.faint, fontFamily: fonts.mono, fontSize: 18 },
  caption: { gap: 2, paddingTop: 6 },
  cardTitle: { color: colors.text, fontSize: 14 },
  cardSubtitle: { color: colors.muted, fontSize: 12 },
  cardAgo: { color: colors.faint, fontSize: 11 },
  playButton: {
    alignItems: "center",
    backgroundColor: colors.accent,
    borderRadius: 16,
    height: 32,
    justifyContent: "center",
    paddingLeft: 2,
    width: 32,
  },
  cardPlay: { position: "absolute", right: 8, top: CARD_WIDTH - 40 },
  tiles: { flexDirection: "row", flexWrap: "wrap", gap: CARD_GAP, paddingHorizontal: GUTTER },
  tile: {
    backgroundColor: colors.surface,
    borderColor: colors.line,
    borderRadius: 8,
    borderWidth: 1,
    flexBasis: "47%",
    flexGrow: 1,
    flexDirection: "row",
    minHeight: TILE_THUMB + 16,
  },
  tilePress: {
    alignItems: "center",
    flex: 1,
    flexDirection: "row",
    gap: 8,
    minWidth: 0,
    padding: 7,
  },
  tileThumb: { backgroundColor: colors.raised, borderRadius: 6, height: TILE_THUMB, width: TILE_THUMB },
  tileText: { flex: 1, minWidth: 0, gap: 2 },
  tilePlay: { alignSelf: "center", marginRight: 8 },
  banner: { paddingHorizontal: GUTTER, paddingTop: 8 },
  heading: { color: colors.text, fontSize: 16, fontWeight: "600" },
  muted: { color: colors.muted, fontSize: 14, textAlign: "center" },
  retry: { alignItems: "center", justifyContent: "center", minHeight: 44, minWidth: 44, paddingHorizontal: 16 },
  error: { color: colors.error, fontSize: 13 },
  disabled: { opacity: 0.35 },
  pressed: { opacity: 0.6 },
}));
