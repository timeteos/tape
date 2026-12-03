import { useEffect } from "react";
import { BottomTabBar, Tabs, type BottomTabBarProps } from "expo-router/js-tabs";
import { View } from "react-native";
import type { Tab } from "@/src/navigation/routes";
import { reset, setShown } from "@/src/navigation/store";
import { useCatalogDriver } from "@/src/navigation/useCatalogDriver";
import { useApp } from "@/src/tape/useAppSnapshot";
import type { ColorValue } from "react-native";
import Svg, { Path } from "react-native-svg";
import PlayerBar from "@/src/components/PlayerBar";
import SharedIcon from "@/src/components/SharedIcon";
import { useSafeAreaInsets } from "react-native-safe-area-context";
import { fonts, useColors } from "@/src/components/theme";

function HomeIcon({ color, size }: { color: ColorValue; size: number }) {
  return (
    <Svg width={size} height={size} viewBox="0 0 24 24" fill="none">
      <Path
        d="M3 10.5L12 3l9 7.5V21a1 1 0 01-1 1H4a1 1 0 01-1-1V10.5z"
        stroke={color}
        strokeWidth={2}
        strokeLinejoin="round"
      />
    </Svg>
  );
}

/** The tab shown, as the navigator's state says (it is the one authority on it). */
function shownTab(props: BottomTabBarProps): Tab {
  const name = props.state.routes[props.state.index].name;
  return name === "library" ? "library" : name === "search" ? "search" : "home";
}

/** The tab bar, with the player above it on every tab. */
function TabBar(props: BottomTabBarProps) {
  const tab = shownTab(props);
  useEffect(() => setShown(tab), [tab]);
  return (
    <View>
      <PlayerBar />
      <BottomTabBar {...props} />
    </View>
  );
}

export const unstable_settings = { initialRouteName: "index" };

export default function TabLayout() {
  const colors = useColors();
  const insets = useSafeAreaInsets();
  const app = useApp();
  // One library session: leaving or changing library empties every stack.
  const session = app?.libraryInfo.databasePath ?? null;
  useEffect(() => () => reset(), [session]);
  useCatalogDriver(session);
  return (
    <Tabs
      tabBar={(props) => <TabBar {...props} />}
      screenOptions={{
        headerShown: false,
        tabBarStyle: {
          backgroundColor: colors.background,
          borderTopColor: colors.line,
          borderTopWidth: 1,
          paddingTop: 8,
          paddingBottom: 8 + insets.bottom,
          height: 56 + insets.bottom,
        },
        tabBarActiveTintColor: colors.text,
        tabBarInactiveTintColor: colors.muted,
        tabBarLabelStyle: {
          fontFamily: fonts.sans,
          fontSize: 11,
          fontWeight: "600",
        },
      }}
    >
      <Tabs.Screen
        name="index"
        options={{
          title: "Home",
          tabBarIcon: ({ color }) => <HomeIcon color={color} size={22} />,
        }}
      />
      <Tabs.Screen
        name="library"
        options={{
          title: "Library",
          tabBarIcon: ({ color }) => (
            <SharedIcon name="library" color={color} size={22} />
          ),
        }}
      />
      <Tabs.Screen
        name="search"
        options={{
          title: "Search",
          tabBarIcon: ({ color }) => (
            <SharedIcon name="search" color={color} size={22} />
          ),
        }}
      />
    </Tabs>
  );
}
