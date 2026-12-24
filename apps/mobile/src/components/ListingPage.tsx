import { ErrorMessage } from "@/src/components/BugReport";
import { useCallback, useState } from "react";
import { StyleSheet, View } from "react-native";

import { CatalogMenu, type MenuTarget } from "./CatalogMenu";
import { DownloadsButton } from "./Downloads";
import LibraryListing, { CatalogLoading, ListingSortButton, useKeptListing } from "./LibraryListing";
import { ScrollMemory } from "./scrollMemory";
import ScreenHeader from "./ScreenHeader";
import { makeStyles } from "./theme";

import { usePageCovered, usePageReady } from "@/src/navigation/PageStack";
import { GROUP_LABELS, type Group, type OpenPage } from "@/src/navigation/routes";
import { tapeMobileClient } from "@/src/tape/client";
import type { TrackRowDto } from "@/src/tape/types";
import { errorMessage, useApp } from "@/src/tape/useAppSnapshot";

/**
 * The Library's Tracks, Albums or Artists, as a page over a tab. It shows
 * the catalog's rows once the catalog is on this listing, and as they last
 * were until then, so that a page uncovered by Back never shows a loading
 * state.
 */
export default function ListingPage({
  group,
  backLabel,
  onBack,
  onOpen,
}: {
  group: Group;
  backLabel: string;
  onBack: () => void;
  /** Opens a page on this page's tab. */
  onOpen: OpenPage;
}) {
  const styles = useStyles();
  const app = useApp();
  const covered = usePageCovered();
  const [scrollMemory] = useState(() => new ScrollMemory());
  const [menu, setMenu] = useState<MenuTarget | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);
  const runAction = useCallback((action: () => Promise<void>) => {
    setActionError(null);
    action().catch((failure) => setActionError(errorMessage(failure)));
  }, []);

  const library = app?.library;
  const data = library?.data;
  // The listing itself: Home and a tag's tracks can still be in the snapshot.
  const listing = library?.listingTags === null && data?.kind === group ? data : null;
  const { kept, live } = useKeptListing(group, listing, library, app != null);
  // The listing slides in once its rows are there.
  usePageReady(kept != null);

  return (
    <View style={styles.screen}>
      <ScreenHeader
        title={GROUP_LABELS[group]}
        onBack={onBack}
        backLabel={backLabel}
        trailing={
          <>
            <DownloadsButton />
            {kept != null ? (
              <ListingSortButton
                listing={kept.data}
                catalogVersion={kept.view.version}
                localOnly={kept.view.localOnly}
                tagged={false}
                disabled={!live}
                runAction={runAction}
              />
            ) : null}
          </>
        }
      />
      {kept != null ? (
        <LibraryListing
          key={group}
          listing={kept.data}
          catalogVersion={kept.view.version}
          scrollKey={kept.scrollKey}
          localOnly={kept.view.localOnly}
          header={kept.view.header}
          scrollMemory={scrollMemory}
          covered={!live || covered}
          currentTrackId={app?.player?.trackId ?? null}
          onPlay={(track: TrackRowDto) => runAction(() => tapeMobileClient.playTrack(track.id))}
          runAction={runAction}
          onOpen={onOpen}
          onMenu={setMenu}
        />
      ) : (
        <CatalogLoading />
      )}
      {actionError != null ? <ErrorMessage title="Library error" detail={actionError} style={styles.error} /> : null}
      <CatalogMenu target={menu} onOpen={onOpen} onClose={() => setMenu(null)} />
    </View>
  );
}

const useStyles = makeStyles((colors) => ({
  screen: { ...StyleSheet.absoluteFill, backgroundColor: colors.background },
  error: { color: colors.error, fontSize: 12, padding: 10 },
}));
