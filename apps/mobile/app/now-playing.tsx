import { useCallback, useRef, useState } from "react";
import { ActivityIndicator, BackHandler, StyleSheet, View } from "react-native";
import { useFocusEffect, useLocalSearchParams, useRouter } from "expo-router";
import Animated, { useAnimatedStyle, useSharedValue, withTiming } from "react-native-reanimated";

import { act } from "@/src/components/Downloads";
import { openFromPlayer } from "@/src/navigation/navigation";
import type { OpenPage } from "@/src/navigation/routes";
import NowPlaying from "@/src/components/NowPlaying";
import type { PlayerBarFrame } from "@/src/components/PlayerBar";
import Tracklist from "@/src/components/Tracklist";
import { tapeMobileClient } from "@/src/tape/client";
import { useApp } from "@/src/tape/useAppSnapshot";
import { makeStyles, useColors } from "@/src/components/theme";

/** How long the Tracklist takes to fade in over Now playing, or out. */
const FADE_MS = 120;

/**
 * The player, over the tabs: Now playing, and the Tracklist as its second
 * page. A down button, the back button and a swipe down close it (a
 * full-screen modal has no native swipe: the player handles its own).
 *
 * The Tracklist fades in over Now playing, which stays under it, and out.
 * Both draw the player's buttons at the same place: under the fade those
 * stay as they are.
 *
 * The Tracklist is drawn once Now playing has landed, unseen, and stays:
 * drawing it takes several frames, which the fade would lose.
 */
export default function NowPlayingScreen() {
  const colors = useColors();
  const styles = useStyles();
  const router = useRouter();
  const app = useApp();
  // Where the player above the tab bar was, when it opened this screen.
  const params = useLocalSearchParams<{ from?: string }>();
  const [from] = useState(() => parseFrame(params.from));
  // Now playing's own close, which shrinks it into that player.
  const closePlayer = useRef<(() => void) | null>(null);
  // What to open once the player has shrunk and the screen has gone.
  const afterClose = useRef<(() => void) | null>(null);
  // Whether the Tracklist is the page shown, and whether it is drawn yet.
  const [tracklist, setTracklist] = useState(false);
  const [tracklistMounted, setTracklistMounted] = useState(false);
  const [compact, setCompact] = useState(false);
  const fade = useSharedValue(0);
  // Whether it has been laid out once, and whether it was asked for before:
  // the fade waits for its first layout.
  const laidOut = useRef(false);
  const fadeOnLayout = useRef(false);
  const showTracklist = useCallback(
    (shown: boolean) => {
      setTracklist(shown);
      if (!shown) {
        // Re-center the tracklist page on the current track after scrolling Tracklist.
        act(() => tapeMobileClient.readTracklistPage(null));
      }
      if (shown && !laidOut.current) {
        setTracklistMounted(true);
        fadeOnLayout.current = true;
        return;
      }
      fadeOnLayout.current = false;
      fade.set(withTiming(shown ? 1 : 0, { duration: FADE_MS }));
    },
    [fade],
  );
  const tracklistLaidOut = () => {
    laidOut.current = true;
    if (!fadeOnLayout.current) return;
    fadeOnLayout.current = false;
    fade.set(withTiming(1, { duration: FADE_MS }));
  };
  const fadeStyle = useAnimatedStyle(() => ({ opacity: fade.get() }));
  const close = useCallback(() => {
    if (router.canGoBack()) router.back();
    else router.replace("/(tabs)");
  }, [router]);

  // Back goes from the tracklist to the player, then closes the screen.
  useFocusEffect(
    useCallback(() => {
      const back = BackHandler.addEventListener("hardwareBackPress", () => {
        if (tracklist) showTracklist(false);
        else if (closePlayer.current) closePlayer.current();
        else return false;
        return true;
      });
      return () => back.remove();
    }, [tracklist, showTracklist]),
  );

  if (app == null) {
    return (
      <View style={styles.centered}>
        <ActivityIndicator color={colors.text} />
      </View>
    );
  }
  // A page opens on the tab under the player (ADR 0016): the tab's page on
  // top may first ask whether to leave it, then the player shrinks into the
  // bar, and the page opens once this screen is gone.
  const openPage: OpenPage = (route, title, track) => {
    // The first page asked for is the one opened.
    if (afterClose.current != null) return;
    openFromPlayer(route, title, track, (done) => {
      afterClose.current = done;
      if (tracklist) showTracklist(false);
      if (closePlayer.current) closePlayer.current();
      else closed();
    });
  };
  const closed = () => {
    close();
    afterClose.current?.();
    afterClose.current = null;
  };
  return (
    <View style={styles.screen}>
      <View
        style={styles.layer}
        accessibilityElementsHidden={tracklist}
        importantForAccessibility={tracklist ? "no-hide-descendants" : "auto"}
      >
        <NowPlaying
          from={from}
          closeRef={closePlayer}
          onClose={closed}
          onLanded={() => setTracklistMounted(true)}
          onCompact={setCompact}
          onOpenTracklist={() => showTracklist(true)}
          onOpenPage={openPage}
        />
      </View>
      {tracklistMounted ? (
        <Animated.View
          style={[styles.layer, fadeStyle]}
          pointerEvents={tracklist ? "auto" : "none"}
          accessibilityElementsHidden={!tracklist}
          importantForAccessibility={tracklist ? "auto" : "no-hide-descendants"}
          onLayout={tracklistLaidOut}
        >
          <Tracklist
            shown={tracklist}
            compact={compact}
            tracklist={app.tracklist}
            player={app.player}
            onBack={() => showTracklist(false)}
            // The Tracklist fades as Now playing, under it, shrinks.
            onMinimize={() => {
              showTracklist(false);
              closePlayer.current?.();
            }}
            onOpenPage={openPage}
          />
        </Animated.View>
      ) : null}
    </View>
  );
}

function parseFrame(param: string | undefined): PlayerBarFrame | null {
  if (param == null) return null;
  try {
    return JSON.parse(param) as PlayerBarFrame;
  } catch {
    return null;
  }
}

const useStyles = makeStyles((colors) => ({
  // See-through, as Now playing is: dragged down, it uncovers the tabs.
  screen: { flex: 1 },
  layer: { ...StyleSheet.absoluteFill },
  centered: {
    flex: 1,
    alignItems: "center",
    justifyContent: "center",
    backgroundColor: colors.background,
  },
}));
