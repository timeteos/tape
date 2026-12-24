import { ReportHost } from "@/src/components/BugReport";
import {
  DarkTheme,
  DefaultTheme,
  ThemeProvider,
  Stack,
} from "expo-router";
import { StatusBar } from "expo-status-bar";
import { useEffect } from "react";
import { Appearance, AppState, Platform } from "react-native";
import { GestureHandlerRootView } from "react-native-gesture-handler";
import { SafeAreaProvider, SafeAreaView } from "react-native-safe-area-context";
import "react-native-reanimated";

import { tapeMobileClient } from "@/src/tape/client";
import { useSnapshotValue } from "@/src/tape/useAppSnapshot";
import RemoteBanner from "@/src/components/RemoteBanner";
import { useColors, type Palette } from "@/src/components/theme";

export default function RootLayout() {
  const colors = useColors();
  // The mode picks the routes, here and nowhere else: the library's screens
  // exist while a library is open (and while the state loads), setup
  // otherwise. Opening or leaving a library replaces the whole stack.
  const needsSetup = useSnapshotValue(state => state?.state === "setup" || state?.state === "error");
  // The theme chosen in Settings overrides the system's appearance for the
  // whole app, native parts included (alerts, keyboard, status bar); "system"
  // follows it again, as it changes through the day.
  const theme = useSnapshotValue(state => state?.state === "home" ? state.app.theme : null);
  useEffect(() => {
    if (theme != null) Appearance.setColorScheme(theme === "system" ? "unspecified" : theme);
  }, [theme]);

  // A phone serves the other devices only while Tape is on screen. iOS's
  // "inactive" (Control Center, a call banner, a permission dialog) is not
  // leaving: only coming back from a real "background" listens again. Calls
  // run one after the other, so the last event is the last transition.
  useEffect(() => {
    let left = false;
    let queue = Promise.resolve();
    const send = (foreground: boolean) => {
      queue = queue.then(() => tapeMobileClient.setForeground(foreground)).catch(() => {});
    };
    const subscription = AppState.addEventListener("change", (next) => {
      if (next === "background") {
        left = true;
        send(false);
      } else if (next === "active" && left) {
        left = false;
        send(true);
      }
    });
    return () => subscription.remove();
  }, []);

  return (
    <GestureHandlerRootView style={{ flex: 1 }}>
    <SafeAreaProvider>
      {/* Screens' own SafeAreaViews inside this one only add what is left of
          the insets (the bottom one, and the top one where the screen is not
          in-tree), so nothing is counted twice on either platform. */}
      <SafeAreaView
        style={{ flex: 1, backgroundColor: colors.background }}
        edges={["top", "left", "right"]}
      >
        <ThemeProvider value={navigationTheme(colors)}>
          <Stack screenOptions={{ statusBarStyle: statusBarStyle(colors) }}>
            <Stack.Protected guard={!needsSetup}>
              <Stack.Screen name="(tabs)" options={{ headerShown: false }} />
              <Stack.Screen
                name="settings"
                options={{
                  headerShown: false,
                  // See-through: the sheet is drawn and moved by the screen
                  // (`settings/_layout.tsx`), over the tabs dimmed.
                  presentation: "transparentModal",
                  animation: "none",
                }}
              />
              <Stack.Screen
                name="now-playing"
                options={{
                  headerShown: false,
                  // See-through, so that a swipe down uncovers the tabs. The
                  // page grows out of the player above the tab bar itself.
                  presentation: "transparentModal",
                  animation: "none",
                }}
              />
              {/* Leaving it ends the sharing: by its own buttons only. */}
              <Stack.Screen
                name="share"
                options={{ headerShown: false, presentation: "fullScreenModal", gestureEnabled: false }}
              />
            </Stack.Protected>
            <Stack.Protected guard={needsSetup}>
              <Stack.Screen name="setup" options={{ headerShown: false }} />
            </Stack.Protected>
          </Stack>
          {/* iOS takes it from each screen (`statusBarStyle`) instead. */}
          {Platform.OS !== "ios" ? <StatusBar style={colors.scheme === "dark" ? "light" : "dark"} /> : null}
        </ThemeProvider>
      </SafeAreaView>
      {/* Over every screen, the modals' too. */}
      <RemoteBanner />
      <ReportHost />
    </SafeAreaProvider>
    </GestureHandlerRootView>
  );
}

/**
 * The status bar's clock, battery and network, drawn to show on the theme's
 * background. On iOS each screen sets it: the system's "auto" follows the
 * phone's appearance, not the theme chosen in Tape. Elsewhere, `StatusBar`.
 */
function statusBarStyle(colors: Palette) {
  if (Platform.OS !== "ios") return undefined;
  return colors.scheme === "dark" ? "light" : "dark";
}

/** The navigation's own surfaces (behind the screens, under the modals) in the app's colors. */
function navigationTheme(colors: Palette) {
  const base = colors.scheme === "dark" ? DarkTheme : DefaultTheme;
  return {
    ...base,
    colors: {
      ...base.colors,
      primary: colors.accent,
      background: colors.background,
      card: colors.surface,
      text: colors.text,
      border: colors.line,
      notification: colors.accent,
    },
  };
}
