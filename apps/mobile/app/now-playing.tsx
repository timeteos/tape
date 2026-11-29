import { useCallback, useEffect, useState } from "react";
import { ActivityIndicator, BackHandler, StyleSheet, View } from "react-native";
import { useFocusEffect, useNavigation, useRouter } from "expo-router";
import Animated, { useAnimatedStyle, useSharedValue, withTiming } from "react-native-reanimated";
import { scheduleOnRN } from "react-native-worklets";

import type { CatalogPageTarget } from "@/src/components/CatalogPage";
import NowPlaying from "@/src/components/NowPlaying";
import Tracklist from "@/src/components/Tracklist";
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
 */
export default function NowPlayingScreen() {
  const colors = useColors();
  const styles = useStyles();
  const router = useRouter();
  const navigation = useNavigation();
  const app = useApp();
  // Whether the Tracklist is the page shown, and whether it is there at all:
  // it stays while it fades out.
  const [tracklist, setTracklist] = useState(false);
  const [tracklistMounted, setTracklistMounted] = useState(false);
  const fade = useSharedValue(0);
  const showTracklist = useCallback(
    (shown: boolean) => {
      setTracklist(shown);
      if (shown) setTracklistMounted(true);
      fade.set(
        withTiming(shown ? 1 : 0, { duration: FADE_MS }, (done) => {
          "worklet";
          if (done && !shown) scheduleOnRN(setTracklistMounted, false);
        }),
      );
    },
    [fade],
  );
  const fadeStyle = useAnimatedStyle(() => ({ opacity: fade.get() }));
  const close = useCallback(() => {
    if (router.canGoBack()) router.back();
    else router.replace("/(tabs)");
  }, [router]);
  // The page already slid out of the screen: the native transition has
  // nothing left to show. The screen goes once its new animation is set,
  // not in the same update, which would still slide it.
  const [swipedAway, setSwipedAway] = useState(false);
  const dismissed = useCallback(() => {
    navigation.setOptions({ animation: "none" });
    setSwipedAway(true);
  }, [navigation]);
  useEffect(() => {
    if (swipedAway) close();
  }, [swipedAway, close]);

  // Back goes from the tracklist to the player, then closes the screen.
  useFocusEffect(
    useCallback(() => {
      const back = BackHandler.addEventListener("hardwareBackPress", () => {
        if (!tracklist) return false;
        showTracklist(false);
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
  // A page opens in the Library, as on the desktop: the player closes as its
  // down button closes it, then the tab opens as Home's shortcuts open it.
  const openPage = (page: CatalogPageTarget) => {
    close();
    router.navigate({
      pathname: "/(tabs)/library",
      params: {
        browse: String(Date.now()),
        tagId: "",
        pageKind: page.kind,
        pageId: page.id,
        pageTitle: page.title,
        highlightTrackId: page.highlightTrackId ?? "",
      },
    });
  };
  return (
    <View style={styles.screen}>
      <View
        style={styles.layer}
        accessibilityElementsHidden={tracklist}
        importantForAccessibility={tracklist ? "no-hide-descendants" : "auto"}
      >
        <NowPlaying
          onClose={close}
          onDismissed={dismissed}
          onOpenTracklist={() => showTracklist(true)}
          onOpenPage={openPage}
        />
      </View>
      {tracklistMounted ? (
        <Animated.View style={[styles.layer, fadeStyle]} pointerEvents={tracklist ? "auto" : "none"}>
          <Tracklist
            tracklist={app.tracklist}
            player={app.player}
            onBack={() => showTracklist(false)}
            onOpenPage={openPage}
          />
        </Animated.View>
      ) : null}
    </View>
  );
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
