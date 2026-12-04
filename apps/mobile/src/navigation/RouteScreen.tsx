import CatalogPage from "@/src/components/CatalogPage";
import ListingPage from "@/src/components/ListingPage";
import TagPage from "@/src/components/TagPage";
import { close, opener } from "./navigation";
import type { Entry, Tab } from "./routes";

/** The screen of a page of a tab's stack: one component per kind of route, the same in every tab. Its pages open on its own tab's stack. */
export default function RouteScreen({ tab, entry, backLabel }: { tab: Tab; entry: Entry; backLabel: string }) {
  const { route } = entry;
  const onBack = () => close(tab, entry.id);
  const onOpen = opener(tab);
  switch (route.kind) {
    case "album":
    case "artist":
      return <CatalogPage entry={entry} route={route} backLabel={backLabel} onBack={onBack} onOpen={onOpen} />;
    case "tag":
      return <TagPage entry={entry} route={route} backLabel={backLabel} onBack={onBack} onOpen={onOpen} />;
    case "listing":
      return <ListingPage group={route.group} backLabel={backLabel} onBack={onBack} onOpen={onOpen} />;
  }
}
