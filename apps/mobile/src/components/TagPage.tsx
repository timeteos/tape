import { ErrorMessage, errorAlert } from "@/src/components/BugReport";
import { useCallback, useEffect, useMemo, useState } from "react";
import { StyleSheet, View } from "react-native";

import { CatalogMenu, menuAt, MoreButton, tagSubject, type MenuTarget } from "./CatalogMenu";
import { DownloadsButton } from "./Downloads";
import LibraryListing, { CatalogLoading, ListingSortButton, useKeptListing } from "./LibraryListing";
import MusicPicker from "./MusicPicker";
import { ScrollMemory } from "./scrollMemory";
import ScreenHeader from "./ScreenHeader";
import {
  canSaveTagEdit,
  confirmDiscardTagEdit,
  planTagEdit,
  RemovalProvider,
  startTagEdit,
  TagEditAdded,
  TagEditHeader,
  TagEditHeading,
  tagEditChanged,
  type TagEdit,
} from "./TagEdit";
import { makeStyles } from "./theme";

import { usePageCovered, usePageReady, usePageSwipeBack } from "@/src/navigation/PageStack";
import { registerLeaveGuard } from "@/src/navigation/guards";
import { takeEditRequest } from "@/src/navigation/navigation";
import type { Entry, OpenPage, Route } from "@/src/navigation/routes";
import { tapeMobileClient } from "@/src/tape/client";
import type { TrackRowDto } from "@/src/tape/types";
import { errorMessage, useApp } from "@/src/tape/useAppSnapshot";

/**
 * A tag's page, the same wherever it opens: its tracks, with their sort, its
 * actions menu and its edit (picture, name, description, tracks to remove,
 * Add music), which a request made when it was opened (`openEditingTag`)
 * starts at once. While it is edited its leave guard asks whether to drop the
 * changes, and a swipe back is off. A deleted tag's page is the core's to
 * remove.
 */
export default function TagPage({
  entry,
  route,
  backLabel,
  onBack,
  onOpen,
}: {
  /** The page in its stack: its leave guard is the entry's. */
  entry: Entry;
  route: Extract<Route, { kind: "tag" }>;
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
  // The tag being edited on this page, and whether Add music is open over it.
  const [edit, setEdit] = useState<TagEdit | null>(null);
  const [adding, setAdding] = useState(false);
  // Whether the page was opened to edit the tag, and has not started yet.
  const [wantsEdit, setWantsEdit] = useState(() => takeEditRequest(route.id));
  const runAction = useCallback((action: () => Promise<void>) => {
    setActionError(null);
    action().catch((failure) => setActionError(errorMessage(failure)));
  }, []);

  const known = app?.tags.tags.find((candidate) => candidate.id === route.id);
  if (wantsEdit && known != null) {
    setWantsEdit(false);
    setEdit(startTagEdit(known));
  }
  const editing = known != null ? edit : null;
  usePageSwipeBack(editing == null);

  const endEdit = useCallback(() => {
    setEdit(null);
    setAdding(false);
  }, []);
  // Changes the edit as it is when the change lands (the photo picker
  // answers later), and not one that ended meanwhile.
  const updateEdit = useCallback((update: (current: TagEdit) => TagEdit) => {
    setEdit((current) => (current == null ? null : update(current)));
  }, []);

  // Leaving the page while it is edited (back, its tab's button, a page or
  // the player over it) first asks whether to drop the changes.
  useEffect(() => {
    if (editing == null || known == null) return;
    return registerLeaveGuard(entry.id, (leave) => {
      const finish = () => {
        endEdit();
        leave();
      };
      if (tagEditChanged(editing, known)) confirmDiscardTagEdit(finish);
      else finish();
    });
  }, [editing, known, entry.id, endEdit]);

  const unavailable = app != null && known == null;

  const library = app?.library;
  const data = library?.data;
  const listingTags = library?.listingTags;
  // Wait for the tag's own listing: Home and other listings can still be in the snapshot.
  const listing = data?.kind === "track" && listingTags?.length === 1 && listingTags[0] === route.id ? data : null;
  const { kept, live } = useKeptListing(`tag:${route.id}`, listing, library, !unavailable && actionError == null);
  // The listing slides in once its rows are there.
  usePageReady(kept != null || unavailable);

  const cancelEdit = () => {
    if (editing == null || known == null) return;
    if (tagEditChanged(editing, known)) confirmDiscardTagEdit(endEdit);
    else endEdit();
  };
  const saveEdit = () => {
    if (editing == null || known == null || !canSaveTagEdit(editing)) return;
    let send: () => Promise<void>;
    try {
      send = planTagEdit(editing, known);
    } catch (problem) {
      // Nothing was sent: the edit stays, to fix.
      errorAlert("Tape", errorMessage(problem));
      return;
    }
    endEdit();
    runAction(send);
  };
  const removed = editing?.removed ?? null;
  const removal = useMemo(() => removed == null ? null : {
    removed,
    toggle: (trackId: string) => updateEdit((current) => {
      const next = new Set(current.removed);
      if (!next.delete(trackId)) next.add(trackId);
      return { ...current, removed: next };
    }),
  }, [removed, updateEdit]);

  const title = known?.name ?? entry.title;
  return (
    <View style={styles.screen}>
      {editing != null ? (
        <TagEditHeader canSave={canSaveTagEdit(editing)} onCancel={cancelEdit} onSave={saveEdit} />
      ) : (
        <ScreenHeader
          title={title}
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
                  tagged
                  disabled={!live}
                  runAction={runAction}
                />
              ) : null}
              {known ? (
                <MoreButton
                  label={`${known.name} actions`}
                  onPress={(event) => setMenu(menuAt(tagSubject(known), event))}
                />
              ) : null}
            </>
          }
        />
      )}
      {kept != null ? (
        <RemovalProvider value={removal}>
          <LibraryListing
            key={`tag:${route.id}`}
            listing={kept.data}
            catalogVersion={kept.view.version}
            scrollKey={kept.scrollKey}
            localOnly={kept.view.localOnly}
            header={kept.view.header}
            tag={known}
            scrollMemory={scrollMemory}
            covered={!live || covered || adding}
            currentTrackId={app?.player?.trackId ?? null}
            onPlay={(track: TrackRowDto) => runAction(() => tapeMobileClient.playTrack(track.id))}
            runAction={runAction}
            onOpen={onOpen}
            onMenu={editing != null ? undefined : setMenu}
            heading={editing != null && known != null ? (
              <TagEditHeading tag={known} edit={editing} onUpdate={updateEdit} onAddMusic={() => setAdding(true)} />
            ) : undefined}
            footer={editing != null ? <TagEditAdded edit={editing} onUpdate={updateEdit} /> : undefined}
            scrollToTop={editing?.startedAt}
          />
        </RemovalProvider>
      ) : unavailable ? (
        <View style={styles.centered}>
          <ErrorMessage title="Tag unavailable" detail="This tag is no longer available." style={styles.error} />
        </View>
      ) : (
        <CatalogLoading />
      )}
      {actionError != null ? <ErrorMessage title="Tag error" detail={actionError} style={styles.error} /> : null}
      <CatalogMenu
        target={menu}
        page={{ kind: "tag", id: route.id }}
        onOpen={onOpen}
        onEditTag={() => known != null && setEdit(startTagEdit(known))}
        onClose={() => setMenu(null)}
      />
      {editing != null && known != null && adding ? (
        <MusicPicker
          tagName={known.name}
          initial={editing.added}
          onCancel={() => setAdding(false)}
          onDone={(added) => {
            updateEdit((current) => ({ ...current, added }));
            setAdding(false);
          }}
        />
      ) : null}
    </View>
  );
}

const useStyles = makeStyles((colors) => ({
  screen: { ...StyleSheet.absoluteFill, backgroundColor: colors.background },
  centered: { flex: 1, alignItems: "center", justifyContent: "center", padding: 24 },
  error: { color: colors.error, fontSize: 12, padding: 10 },
}));
