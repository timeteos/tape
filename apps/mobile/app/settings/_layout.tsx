import { Stack } from "expo-router";

/**
 * Settings, presented from the bottom over the tabs. Its own pages (library,
 * listening, storage) push inside the sheet; a link to one of them opens the
 * sheet on Settings with that page over it.
 */
export const unstable_settings = { initialRouteName: "index" };

export default function SettingsLayout() {
  return <Stack screenOptions={{ headerShown: false }} />;
}
