import {
  DarkTheme,
  DefaultTheme,
  ThemeProvider,
  Stack,
} from "expo-router";
import { StatusBar } from "expo-status-bar";
import { useColorScheme } from "react-native";
import { GestureHandlerRootView } from "react-native-gesture-handler";
import { SafeAreaProvider, SafeAreaView } from "react-native-safe-area-context";
import "react-native-reanimated";

import { useAppSnapshot } from "@/src/tape/useAppSnapshot";

export default function RootLayout() {
  const colorScheme = useColorScheme();
  // The mode picks the routes, here and nowhere else: the library's screens
  // exist while a library is open (and while the state loads), setup
  // otherwise. Opening or leaving a library replaces the whole stack.
  const { state } = useAppSnapshot();
  const needsSetup = state?.state === "setup" || state?.state === "error";

  return (
    <GestureHandlerRootView style={{ flex: 1 }}>
    <SafeAreaProvider>
      {/* Screens' own SafeAreaViews inside this one only add what is left of
          the insets (the bottom one, and the top one where the screen is not
          in-tree), so nothing is counted twice on either platform. */}
      <SafeAreaView
        style={{ flex: 1, backgroundColor: "#101214" }}
        edges={["top", "left", "right"]}
      >
        <ThemeProvider
          value={colorScheme === "dark" ? DarkTheme : DefaultTheme}
        >
          <Stack>
            <Stack.Protected guard={!needsSetup}>
              <Stack.Screen name="(tabs)" options={{ headerShown: false }} />
              <Stack.Screen
                name="settings"
                options={{ headerShown: false, presentation: "modal" }}
              />
              <Stack.Screen
                name="now-playing"
                options={{
                  headerShown: false,
                  // See-through, so that a swipe down uncovers the tabs.
                  presentation: "transparentModal",
                  animation: "slide_from_bottom",
                }}
              />
            </Stack.Protected>
            <Stack.Protected guard={needsSetup}>
              <Stack.Screen name="setup" options={{ headerShown: false }} />
            </Stack.Protected>
          </Stack>
          <StatusBar style="auto" />
        </ThemeProvider>
      </SafeAreaView>
    </SafeAreaProvider>
    </GestureHandlerRootView>
  );
}
