import { useEffect, type ReactNode } from "react";
import { BackHandler } from "react-native";

import PageStack from "./PageStack";
import RouteScreen from "./RouteScreen";
import { routeTitle, TAB_NAMES, type Tab } from "./routes";
import { back, close, toRoot, useStack } from "./store";

import { useTabFocus, useTabRoot } from "@/src/tape/useTabFocus";

/**
 * A tab: its root screen and the pages over it (ADR 0016). The system's Back
 * closes the page on top while the tab is shown; the tab's button, pressed
 * while it is shown, closes them all.
 */
export default function TabStack({ tab, root }: { tab: Tab; root: ReactNode }) {
  const entries = useStack(tab);
  const focus = useTabFocus();
  useTabRoot(() => toRoot(tab));

  const hasPages = entries.length > 0;
  useEffect(() => {
    if (focus !== "here" || !hasPages) return;
    const subscription = BackHandler.addEventListener("hardwareBackPress", () => {
      back(tab);
      return true;
    });
    return () => subscription.remove();
  }, [focus, hasPages, tab]);

  const items = entries.map((entry, at) => ({
    key: entry.key,
    node: (
      <RouteScreen
        tab={tab}
        entry={entry}
        backLabel={at === 0 ? TAB_NAMES[tab] : routeTitle(entries[at - 1].route)}
      />
    ),
  }));
  return <PageStack root={root} items={items} onBack={(key) => close(tab, key)} />;
}
