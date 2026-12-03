import { useEffect, useRef, useState } from "react";

import { CatalogPlanner, type Command } from "./catalog";
import { getCatalogView, reportCatalogFailure, useCatalogView } from "./store";

import { tapeMobileClient } from "@/src/tape/client";
import { errorMessage } from "@/src/tape/useAppSnapshot";

function send(command: Command): Promise<void> {
  switch (command.kind) {
    case "showHome":
      return tapeMobileClient.showHome();
    case "showTag":
      return tapeMobileClient.dispatchLibrary({ kind: "showTag", tagId: command.tagId });
    case "showGroup":
      return tapeMobileClient.dispatchLibrary({ kind: "showGroup", group: command.group });
    case "showAlbum":
      return tapeMobileClient.showAlbum(command.albumId);
    case "showArtist":
      return tapeMobileClient.showArtist(command.artistId);
  }
}

/**
 * The one driver of the core's catalog view (ADR 0016, section 3): mounted
 * once, in the tabs layout. It puts the catalog on what is on top of the tab
 * shown (or on what the Add music sheet browses), one command at a time.
 * `session`: the library session open, if any.
 */
export function useCatalogDriver(session: string | null) {
  const view = useCatalogView();
  const [planner] = useState(() => new CatalogPlanner());
  const pumping = useRef(false);

  // A session that ends (or the driver unmounted) takes what was sent and
  // wanted with it: a command still running ends the pump.
  useEffect(() => () => planner.forget(), [planner, session]);

  useEffect(() => {
    if (session == null) return;
    // As it is now, not as rendered: a session that changed emptied the
    // stacks just before (`reset`), and its old pages are not wanted.
    const now = getCatalogView();
    planner.want(now.target, now.overridden, now.attempt);
    if (pumping.current) return;
    pumping.current = true;
    void (async () => {
      try {
        for (let step = planner.next(); step != null; step = planner.next()) {
          try {
            await send(step.command);
            planner.finish(true);
            reportCatalogFailure(null);
          } catch (failure) {
            // The page of the target shows it, with Try again (`retryCatalog`).
            planner.finish(false);
            reportCatalogFailure({ target: step.target, message: errorMessage(failure) });
          }
        }
      } finally {
        pumping.current = false;
      }
    })();
  }, [session, view, planner]);
}
