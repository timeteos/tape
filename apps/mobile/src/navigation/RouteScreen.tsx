import CatalogPage from "@/src/components/CatalogPage";
import ListingPage from "@/src/components/ListingPage";
import TagPage from "@/src/components/TagPage";
import { close, dismiss, open } from "./store";
import type { Entry, Tab } from "./routes";

/** The screen of a page of a tab's stack: one component per kind of route, the same in every tab. */
export default function RouteScreen({ tab, entry, backLabel }: { tab: Tab; entry: Entry; backLabel: string }) {
  const { route } = entry;
  const onBack = () => close(tab, entry.key);
  switch (route.kind) {
    case "album":
    case "artist":
      return (
        <CatalogPage
          target={route}
          backLabel={backLabel}
          onBack={onBack}
          onOpen={open}
          onGone={() => dismiss(tab, entry.key)}
        />
      );
    case "tag":
      return (
        <TagPage
          route={route}
          entryKey={entry.key}
          backLabel={backLabel}
          onBack={onBack}
          onGone={() => dismiss(tab, entry.key)}
        />
      );
    case "listing":
      return <ListingPage group={route.group} backLabel={backLabel} onBack={onBack} />;
  }
}
