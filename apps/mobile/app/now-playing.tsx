import { useCallback, useEffect, useState } from "react";
import { ActivityIndicator, BackHandler, View } from "react-native";
import { useFocusEffect, useNavigation, useRouter } from "expo-router";

import NowPlaying from "@/src/components/NowPlaying";
import Tracklist from "@/src/components/Tracklist";
import { useApp } from "@/src/tape/useAppSnapshot";
import { makeStyles, useColors } from "@/src/components/theme";

/**
 * The player, over the tabs: Now playing, and the Tracklist as its second
 * page. A down button, the back button and a swipe down close it (a
 * full-screen modal has no native swipe: the player handles its own).
 */
export default function NowPlayingScreen() {
  const colors = useColors();
  const styles = useStyles();
  const router = useRouter();
  const navigation = useNavigation();
  const app = useApp();
  const [tracklist, setTracklist] = useState(false);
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
        setTracklist(false);
        return true;
      });
      return () => back.remove();
    }, [tracklist]),
  );

  if (app == null) {
    return (
      <View style={styles.centered}>
        <ActivityIndicator color={colors.text} />
      </View>
    );
  }
  return tracklist ? (
    <Tracklist
      tracklist={app.tracklist}
      paused={app.player?.status !== "playing"}
      onBack={() => setTracklist(false)}
    />
  ) : (
    <NowPlaying
      onClose={close}
      onDismissed={dismissed}
      onOpenTracklist={() => setTracklist(true)}
      // The page opens in the Library, as on the desktop: the player closes
      // as its down button closes it, then the tab opens as Home's shortcuts
      // open it.
      onOpenPage={(page) => {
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
      }}
    />
  );
}

const useStyles = makeStyles((colors) => ({
  centered: {
    flex: 1,
    alignItems: "center",
    justifyContent: "center",
    backgroundColor: colors.background,
  },
}));
