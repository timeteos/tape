import type { EntryDto, LibraryGroupByDto, RouteDto, StackDto } from "@/src/tape/types";

/** The three tabs, each with a stack of pages over its root (the core's `home`, `library` and `search` stacks). */
export type Tab = Extract<StackDto, "home" | "library" | "search">;

export const TAB_NAMES: Record<Tab, string> = { home: "Home", library: "Library", search: "Search" };

/** The Library's listings (and the groups the Add music sheet browses). */
export type Group = LibraryGroupByDto;

export const GROUP_LABELS: Record<Group, string> = { track: "Tracks", album: "Albums", artist: "Artists" };

/** What a page shows: an album, an artist, a tag or a listing. */
export type Route = RouteDto;

/** A page of a stack, as the core serves it: its entry id is unique per push. */
export type Entry = EntryDto;

/** Opens a page. `title` is what the page is called until the core loads it; `track`, a search result's highlighted track. */
export type OpenPage = (route: Route, title: string, track?: string) => void;

/** Whether two routes are the same page: the same kind and id. */
export function sameRoute(a: Route, b: Route): boolean {
  if (a.kind === "listing") return b.kind === "listing" && a.group === b.group;
  return a.kind === b.kind && "id" in b && a.id === b.id;
}
