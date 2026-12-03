/** The three tabs, each with a stack of pages over its root. */
export type Tab = "home" | "library" | "search";

export const TAB_NAMES: Record<Tab, string> = { home: "Home", library: "Library", search: "Search" };

/** The Library's listings (and the groups the Add music sheet browses). */
export type Group = "track" | "album" | "artist";

export const GROUP_LABELS: Record<Group, string> = { track: "Tracks", album: "Albums", artist: "Artists" };

/** An album or artist page. */
export type CatalogPageTarget = {
  kind: "album" | "artist";
  id: string;
  title: string;
  /** The track the search result pointed at, shown highlighted. */
  highlightTrackId?: string;
};

export type TagRoute = {
  kind: "tag";
  id: string;
  /** The tag's name as the card that opened it showed it. */
  title: string;
  /** A request to edit the tag; a new value on the page on top starts its edit. */
  edit?: number;
};

export type ListingRoute = { kind: "listing"; group: Group };

export type Route = CatalogPageTarget | TagRoute | ListingRoute;

/** A page of a stack. The key is unique per push: the same album twice is two entries. */
export type Entry = { key: string; route: Route };

/** Whether two routes are the same page: the same kind and id. */
export function sameSubject(a: Route, b: Route): boolean {
  if (a.kind === "listing") return b.kind === "listing" && a.group === b.group;
  return a.kind === b.kind && "id" in b && a.id === b.id;
}

/** What a page is called where another page goes back to it. */
export function routeTitle(route: Route): string {
  return route.kind === "listing" ? GROUP_LABELS[route.group] : route.title;
}
