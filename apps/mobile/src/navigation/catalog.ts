import type { Group, Route, Tab } from "./routes";

/**
 * What the catalog (the core's one view) has to show for the screen on top.
 * `none`: the screen does not use the catalog (a root of the Library or of
 * Search): it stays as it is.
 */
export type Target =
  | { kind: "none" }
  | { kind: "home" }
  | { kind: "tag"; id: string }
  | { kind: "group"; group: Group }
  | { kind: "album"; id: string }
  | { kind: "artist"; id: string };

export type Command =
  | { kind: "showHome" }
  | { kind: "showTag"; tagId: string }
  | { kind: "showGroup"; group: Group }
  | { kind: "showAlbum"; albumId: string }
  | { kind: "showArtist"; artistId: string };

export const NO_TARGET: Target = { kind: "none" };

/** The target of a page. */
export function routeTarget(route: Route): Target {
  switch (route.kind) {
    case "album":
    case "artist":
    case "tag":
      return { kind: route.kind, id: route.id };
    case "listing":
      return { kind: "group", group: route.group };
  }
}

/** The target of what is on top of a tab: its top page, else its root. */
export function topTarget(tab: Tab, route: Route | null): Target {
  if (route != null) return routeTarget(route);
  return tab === "home" ? { kind: "home" } : NO_TARGET;
}

export function sameTarget(a: Target, b: Target): boolean {
  if (a.kind !== b.kind) return false;
  switch (a.kind) {
    case "group":
      return a.group === (b as typeof a).group;
    case "tag":
    case "album":
    case "artist":
      return a.id === (b as typeof a).id;
    default:
      return true;
  }
}

/** The one command that puts the catalog on `target`, `null` when it needs none. */
export function targetCommand(target: Target): Command | null {
  switch (target.kind) {
    case "none":
      return null;
    case "home":
      return { kind: "showHome" };
    case "tag":
      return { kind: "showTag", tagId: target.id };
    case "group":
      return { kind: "showGroup", group: target.group };
    case "album":
      return { kind: "showAlbum", albumId: target.id };
    case "artist":
      return { kind: "showArtist", artistId: target.id };
  }
}

/**
 * Decides which command goes next: the latest target only, one command at a
 * time, none for the target last sent successfully. It sends nothing itself.
 */
export class CatalogPlanner {
  private wanted: Target = NO_TARGET;
  private overridden = false;
  /** What the catalog was last put on. */
  private sent: Target | null = null;
  /** What was refused: not tried again until the wanted target changes. */
  private failed: Target | null = null;
  private running: Target | null = null;
  private discard = false;
  private attempt = 0;

  /**
   * The target now wanted, whether an override (the Add music sheet) is what
   * wants it, and the user's attempt: a new one tries a failed target again.
   */
  want(target: Target, overridden: boolean, attempt = 0) {
    // The override starting or ending changes the view under the tab: what it
    // wants is sent again, even if it is what was sent before.
    if (overridden !== this.overridden) this.sent = null;
    this.overridden = overridden;
    if (!sameTarget(target, this.wanted) || attempt !== this.attempt) this.failed = null;
    this.attempt = attempt;
    this.wanted = target;
  }

  /** The next command, `null` when there is none or one is running. It must be followed by `finish`. */
  next(): { target: Target; command: Command } | null {
    if (this.running != null) return null;
    const target = this.wanted;
    const command = targetCommand(target);
    if (command == null) return null;
    if (this.sent != null && sameTarget(this.sent, target)) return null;
    if (this.failed != null && sameTarget(this.failed, target)) return null;
    this.running = target;
    return { target, command };
  }

  /** The command of `next` is done: `ok` when the core took it. */
  finish(ok: boolean) {
    const target = this.running;
    this.running = null;
    if (target == null) return;
    if (this.discard) {
      // It ran as the session ended: it says nothing of the next one's catalog.
      this.discard = false;
    } else if (ok) {
      this.sent = target;
      this.failed = null;
    } else {
      this.failed = target;
    }
  }

  /** The session ended: the catalog is not ours any more, and nothing is wanted of it. */
  forget() {
    this.wanted = NO_TARGET;
    this.sent = null;
    this.failed = null;
    this.discard = this.running != null;
  }
}
