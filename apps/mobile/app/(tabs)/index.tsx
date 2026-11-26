import { useCallback, useEffect, useState } from "react";
import { ActivityIndicator, BackHandler, Image, Pressable, ScrollView, View } from "react-native";
import { Text } from "@/src/components/Text";
import { useRouter } from "expo-router";
import { useTabFocus, useTabRoot } from "@/src/tape/useTabFocus";

import { albumSubject, CatalogMenu, menuAt, type MenuTarget } from "@/src/components/CatalogMenu";
import CatalogPage, { useShownPage, type CatalogPageTarget } from "@/src/components/CatalogPage";
import { PageLayers } from "@/src/components/PageLayer";
import ScreenHeader from "@/src/components/ScreenHeader";
import SharedIcon from "@/src/components/SharedIcon";
import { tapeMobileClient } from "@/src/tape/client";
import { plural, timeAgo } from "@/src/tape/format";
import type {
  DatedAlbumDto,
  HomeDto,
  PlayedDto,
  TagSummaryDto,
  TrackRowDto,
} from "@/src/tape/types";
import { errorMessage, imageUri, useAppSnapshot } from "@/src/tape/useAppSnapshot";
import { fonts, makeStyles, useColors } from "@/src/components/theme";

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
  artworkPath: string | null;
  /** The play button plays nothing when none of the tracks is on this phone. */
  playable: boolean;
};

export default function HomeScreen() {
  const colors = useColors();
  const styles = useStyles();
  const router = useRouter();
  const snapshot = useAppSnapshot();
  const app = snapshot.state?.state === "home" ? snapshot.state.app : null;
  const ready = app != null;
  // Home is dropped from the snapshot while the tab is not shown; the last one
  // stays here to show while the fresh one arrives.
  const [lastHome, setLastHome] = useState<HomeDto | null>(null);
  const fresh = app?.home ?? null;
  if (fresh != null && fresh !== lastHome) setLastHome(fresh);
  if (!ready && lastHome != null) setLastHome(null);
  const home = fresh ?? lastHome;

  const [page, setPage] = useState<CatalogPageTarget | null>(null);
  const [menu, setMenu] = useState<MenuTarget | null>(null);
  const [error, setError] = useState<string | null>(null);
  // No page outlives the session.
  if (!ready && page != null) setPage(null);

  // The album open over an artist's page, for the page it was opened on.
  const [opened, setOpened] = useState<{ on: CatalogPageTarget; album: CatalogPageTarget } | null>(null);
  const album = opened != null && opened.on === page ? opened.album : null;
  // Home publishes while this tab is shown. Its page stays while another tab
  // is shown, and comes back with the tab; its button, pressed here, closes it.
  const focus = useTabFocus();
  useTabRoot(() => setPage(null));
  const focused = focus === "here";
  useEffect(() => {
    if (!focused || !ready) return;
    tapeMobileClient.showHome().catch((failure) => setError(errorMessage(failure)));
    return () => {
      // Not shown, not computed.
      void tapeMobileClient.hideHome().catch(() => {});
    };
  }, [focused, ready]);

  // The catalog shows this tab's page while the tab is there; closing it
  // brings back the library listing the Library tab showed before.
  useShownPage(ready && focus === "here", album ?? page, app?.library.data, (failure) => setError(errorMessage(failure)));

  const closePage = useCallback(() => {
    setError(null);
    setPage(null);
  }, []);
  useEffect(() => {
    if (!focused || page == null) return;
    // Back closes the album over an artist's page first, then the page.
    const subscription = BackHandler.addEventListener("hardwareBackPress", () => {
      if (album != null) setOpened(null);
      else closePage();
      return true;
    });
    return () => subscription.remove();
  }, [closePage, focused, page, album]);

  const open = useCallback(
    (subject: Subject) => {
      setError(null);
      if (subject.kind === "tag") {
        router.navigate({
          pathname: "/(tabs)/library",
          params: { browse: String(Date.now()), tagId: subject.id },
        });
        return;
      }
      setPage({ kind: subject.kind, id: subject.id, title: subject.title });
    },
    [router],
  );
  const play = useCallback((subject: Subject) => {
    setError(null);
    tapeMobileClient
      .playCollection(subject.kind, subject.id, false)
      .catch((failure) => setError(errorMessage(failure)));
  }, []);

  const openSettings = useCallback(() => router.push("/settings"), [router]);

  const player = app?.player ?? null;
  const shownError = error ?? app?.status.lastError ?? snapshot.error;
  if (app == null) {
    return (
      <View style={styles.screen}>
        <HomeHeader onSettings={openSettings} />
        <View style={styles.centered}>
          {snapshot.error != null ? (
            <>
              <Text accessibilityRole="header" style={styles.heading}>Unable to start Tape</Text>
              <Text accessibilityRole="alert" style={styles.error}>{snapshot.error}</Text>
              <Pressable
                accessibilityRole="button"
                accessibilityLabel="Try again"
                onPress={() => void snapshot.refresh()}
                style={styles.retry}
              >
                <Text style={styles.muted}>Try again</Text>
              </Pressable>
            </>
          ) : snapshot.state == null || snapshot.state.state === "loading" ? (
            <ActivityIndicator accessibilityLabel="Loading" color={colors.text} />
          ) : (
            <Text style={styles.muted}>Open a library to see it here.</Text>
          )}
        </View>
      </View>
    );
  }

  return (
    <View style={styles.screen}>
      {/* The page opens over Home, which keeps its scroll for the way back. */}
      <PageLayers
        onBack={closePage}
        under={
          <>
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
                <SharedIcon name="music" size={32} color={colors.faint} />
                <Text accessibilityRole="header" style={styles.heading}>Your library is empty</Text>
                <Text style={styles.muted}>
                  Its tracks will appear here as they arrive from other devices.
                </Text>
              </View>
            ) : (
              <HomeSections home={home} onOpen={open} onPlay={play} onMenu={setMenu} />
            )}
          </>
        }
      >
        {page != null ? (
          <CatalogPage
            key={`${page.kind}:${page.id}`}
            target={page}
            data={app.library.data}
            currentTrackId={player?.trackId ?? null}
            isPlaying={player?.status === "playing"}
            error={error}
            covered={focus !== "here"}
            backLabel="Home"
            onBack={closePage}
            album={album}
            onAlbum={(next) => setOpened(next != null && page != null ? { on: page, album: next } : null)}
            onOpen={(next) => {
              setError(null);
              setPage(next);
            }}
            onPlay={(track: TrackRowDto) => {
              // Rows that are not on this phone have no play action (never streams).
              if (track.file !== "local") return;
              tapeMobileClient.playTrack(track.id).catch((failure) => setError(errorMessage(failure)));
            }}
            onPlayAll={(shuffled) =>
              tapeMobileClient
                .playView(app.library.version, shuffled)
                .catch((failure) => setError(errorMessage(failure)))
            }
          />
        ) : null}
      </PageLayers>
      <CatalogMenu
        target={menu}
        onOpen={(next) => {
          setError(null);
          setPage(next);
        }}
        onClose={() => setMenu(null)}
      />
    </View>
  );
}

/** Settings is not a tab: it opens from the button at the right of Home's header. */
function HomeHeader({ onSettings }: { onSettings: () => void }) {
  const styles = useStyles();
  return (
    <ScreenHeader
      title="Home"
      trailing={
        <Pressable
          accessibilityRole="button"
          accessibilityLabel="Settings"
          onPress={onSettings}
          style={({ pressed }) => [styles.settingsButton, pressed && styles.pressed]}
        >
          <SharedIcon name="settings" size={22} />
        </Pressable>
      }
    />
  );
}

function HomeSections({
  home,
  onOpen,
  onPlay,
  onMenu,
}: {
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
    <ScrollView contentContainerStyle={styles.content}>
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
        artworkPath: album.artworkPath,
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
        artworkPath: artist.artworkPath,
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
        artworkPath: tag.imageUri,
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
    artworkPath: album.artworkPath,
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
            ? (event) => onMenu(menuAt(albumSubject(subject.id, subject.title, card.subtitle, card.artworkPath), event))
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
  if (card.artworkPath != null) {
    return <Image source={{ uri: imageUri(card.artworkPath) }} style={styles.picture} />;
  }
  const kind = card.subject.kind;
  return (
    <View style={[styles.picture, styles.emptyPicture]}>
      {kind === "tag" ? (
        <Text style={styles.hash}>#</Text>
      ) : (
        <SharedIcon name={kind === "artist" ? "person" : "music"} size={32} color={colors.faint} />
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
  return (
    <View style={styles.tile}>
      <Pressable
        accessibilityRole="button"
        accessibilityLabel={`Tag ${name}, ${tracks}`}
        onPress={() => onOpen(subject)}
        style={({ pressed }) => [styles.tilePress, pressed && styles.pressed]}
      >
        {tag.imageUri != null ? (
          <Image source={{ uri: imageUri(tag.imageUri) }} style={styles.tileThumb} />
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
