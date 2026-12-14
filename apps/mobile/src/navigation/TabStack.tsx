import { useEffect, type ReactNode } from "react";
import { BackHandler } from "react-native";

import { back, close, toRoot, useStack } from "./navigation";
import PageStack from "./PageStack";
import RouteScreen from "./RouteScreen";
import { TAB_NAMES, type Tab } from "./routes";

import { useTabFocus, useTabRoot } from "@/src/tape/useTabFocus";

/**
 * A tab: its root screen and the pages of its stack over it (ADR 0016). The
 * system's Back closes the page on top while the tab is shown; the tab's
 * button, pressed while it is shown, closes them all, or with none open
 * scrolls the root to its top (`onRootTop`).
 */
export default function TabStack({ tab, root, onRootTop }: {
  tab: Tab;
  root: ReactNode;
  onRootTop: () => void;
}) {
  const entries = useStack(tab);
  const focus = useTabFocus();
  const hasPages = entries.length > 0;
  useTabRoot(() => (hasPages ? toRoot(tab) : onRootTop()));

  useEffect(() => {
    if (focus !== "here" || !hasPages) return;
    const subscription = BackHandler.addEventListener("hardwareBackPress", () => {
      back(tab);
      return true;
    });
    return () => subscription.remove();
  }, [focus, hasPages, tab]);

  const items = entries.map((entry, at) => ({
    key: String(entry.id),
    node: (
      <RouteScreen
        tab={tab}
        entry={entry}
        backLabel={at === 0 ? TAB_NAMES[tab] : entries[at - 1].title}
      />
    ),
  }));
  return <PageStack root={root} items={items} onBack={(key) => close(tab, Number(key))} />;
}
