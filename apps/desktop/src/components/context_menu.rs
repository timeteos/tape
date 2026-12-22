use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    App, Context, Entity, MouseDownEvent, Pixels, Point, SharedString, Window, div, px, rems,
};
use tape_app::{
    AppCommand, CollectionFiles, DownloadPlan, DownloadScope, ExportScope, FileStatus, Page,
    PlaybackCommand, QueueSource, RemovalPlan, TagViewModel, TrackRowViewModel,
};
use tape_core::{ArtistId, TagId, TrackId};

use crate::components::metadata_editor::EditorOrigin;
use crate::components::ui::{anchored_menu, h_flex, v_flex};
use crate::helpers::format_bytes;
use crate::helpers::tracks_text;
use crate::root::{
    CollectionContextMenu, Collections, Overlay, Surface, TagContextMenu, TagTarget, TapeRoot,
    TrackContextMenuContext, TracklistMenuEntry,
};
use crate::theme::theme;

/// What a menu item does when clicked.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum MenuAction {
    /// Open the album or artist, named for now `.1`.
    OpenDetail(Page, String),
    Queue {
        source: QueueSource,
        next: bool,
    },
    Download(DownloadScope),
    /// Remove the files from this device (asks first); `name` is for the title.
    Remove {
        scope: DownloadScope,
        name: String,
    },
    /// Export tagged copies (and playlist/image for tags) to a chosen folder.
    Export(ExportScope),
    /// Send copies to another library on the network.
    Share(ExportScope),
    Edit(Vec<TrackId>),
    /// Edit the tracks of these albums or artists.
    EditCollections(Collections),
    /// Rename or edit the photos of the artist called `name`.
    RenameArtist(ArtistId, String),
    PickTag {
        target: TagTarget,
        position: Point<Pixels>,
    },
    /// Delete from the library (asks first).
    DeleteTracks {
        scope: DownloadScope,
        name: String,
    },
    DeleteTag {
        tag_id: TagId,
        name: String,
    },
    /// Take the entry off the tracklist, if it is still at that version.
    RemoveFromTracklist {
        version: tape_app::TracklistVersion,
        position: usize,
    },
}

/// One line of a context menu.
#[derive(Debug, PartialEq)]
pub(crate) enum Entry {
    Item {
        label: SharedString,
        /// A disabled item is muted and does nothing.
        enabled: bool,
        action: MenuAction,
    },
    /// Muted text that does nothing.
    Label(SharedString),
    Separator,
}

impl Entry {
    pub(crate) fn item(label: impl Into<SharedString>, enabled: bool, action: MenuAction) -> Self {
        Self::Item {
            label: label.into(),
            enabled,
            action,
        }
    }
}

/// A Zed-style context menu at `position`, kept inside the window. It sits
/// on a full-window backdrop that swallows clicks; a click on it calls
/// `on_dismiss`, a click on an item `on_action`.
pub(crate) fn render_context_menu(
    id: &'static str,
    position: Point<Pixels>,
    entries: Vec<Entry>,
    on_action: impl Fn(&MenuAction, &mut Window, &mut App) + 'static,
    on_dismiss: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
) -> gpui::AnyElement {
    let t = theme();
    let on_action = Rc::new(on_action);

    let item = |index: usize| {
        h_flex()
            .id((id, index))
            .h(px(24.))
            .px(px(6.))
            .rounded_sm()
            .text_size(rems(13. / 16.))
    };
    let menu = v_flex()
        .id(id)
        .min_w(px(180.))
        .p(px(4.))
        .bg(t.bg_surface)
        .border_1()
        .border_color(t.border_modal)
        .rounded_lg()
        .shadow_lg()
        .children(entries.into_iter().enumerate().map(|(index, entry)| {
            match entry {
                Entry::Separator => div()
                    .my_1()
                    .h(px(1.))
                    .w_full()
                    .bg(t.divider)
                    .into_any_element(),
                Entry::Label(label) => item(index)
                    .text_color(t.text_muted)
                    .child(label)
                    .into_any_element(),
                Entry::Item {
                    label,
                    enabled,
                    action,
                } => {
                    let on_action = on_action.clone();
                    item(index)
                        .justify_between()
                        .gap_3()
                        .child(label)
                        .when(enabled, |this| {
                            this.cursor_pointer()
                                .text_color(t.text_primary)
                                .hover(|style| style.bg(theme().ghost_hover))
                                .active(|style| style.bg(theme().ghost_selected))
                                .on_click(move |_, window, cx| {
                                    cx.stop_propagation();
                                    on_action(&action, window, cx);
                                })
                        })
                        .when(!enabled, |this| this.text_color(t.text_muted))
                        .into_any_element()
                }
            }
        }));

    anchored_menu(position, menu, on_dismiss)
}

/// The scope of a few tracks: one track alone is `Track` (a missing file
/// is downloaded again).
pub(crate) fn tracks_scope(tracks: &[TrackId]) -> DownloadScope {
    match tracks {
        [track] => DownloadScope::Track(track.clone()),
        tracks => DownloadScope::Tracks(tracks.to_vec()),
    }
}

/// How a title names a track or a few: `"Sing"`, `3 tracks`.
fn tracks_name(tracks: &[TrackId], title: &str) -> String {
    match tracks.len() {
        1 => format!("\"{title}\""),
        count => format!("{count} tracks"),
    }
}

/// The download entry of a menu: its label, and whether it acts.
fn download_entry(plan: Option<&DownloadPlan>) -> (String, bool) {
    match plan {
        Some(plan) if plan.tracks > 0 => (
            format!(
                "Download {} · {}",
                tracks_text(plan.tracks as usize),
                format_bytes(plan.bytes)
            ),
            true,
        ),
        _ => ("Download".to_owned(), false),
    }
}

/// The removal entry of a menu: its label, and whether it acts.
fn removal_entry(plan: Option<&RemovalPlan>) -> (String, bool) {
    match plan {
        Some(plan) if plan.tracks > 0 => {
            (format!("Remove from this device ({})", plan.tracks), true)
        }
        Some(plan) if plan.auto_kept > 0 || plan.playing.is_some() => {
            ("Remove from this device".to_owned(), true)
        }
        _ => ("Remove from this device".to_owned(), false),
    }
}

/// The entries of a menu for tracks: of one track, or of a selection.
/// `can_queue`: the tracklist is not empty.
/// `has_queue`: the manual Queue has at least one upcoming entry.
fn track_entries(
    menu: &TrackContextMenuContext,
    can_queue: bool,
    has_queue: bool,
    can_export: bool,
) -> Vec<Entry> {
    let name = tracks_name(&menu.tracks, &menu.track_title);
    let scope = tracks_scope(&menu.tracks);
    let (download_label, can_download) = download_entry(menu.download.as_ref());
    let (removal_label, can_remove) = removal_entry(menu.removal.as_ref());
    let can_export_tracks = can_export
        && if menu.tracks.len() > 1 {
            menu.removal
                .as_ref()
                .is_some_and(|plan| plan.local_tracks > 0)
        } else {
            menu.local
        };
    let files = [
        Entry::item(
            download_label,
            can_download,
            MenuAction::Download(scope.clone()),
        ),
        Entry::item(
            removal_label,
            can_remove,
            MenuAction::Remove {
                scope: scope.clone(),
                name: name.clone(),
            },
        ),
        Entry::item(
            "Export…",
            can_export_tracks,
            MenuAction::Export(ExportScope::Tracks(menu.tracks.clone())),
        ),
        Entry::item(
            "Give to someone nearby",
            can_export_tracks,
            MenuAction::Share(ExportScope::Tracks(menu.tracks.clone())),
        ),
        Entry::Separator,
    ];
    let delete = Entry::item(
        "Delete from library…",
        true,
        MenuAction::DeleteTracks { scope, name },
    );
    let pick_tag = |target, label: &str| {
        Entry::item(
            label.to_owned(),
            true,
            MenuAction::PickTag {
                target,
                position: menu.position,
            },
        )
    };
    if menu.tracks.len() > 1 {
        let count = menu.tracks.len();
        [
            Entry::Label(format!("{count} tracks selected").into()),
            pick_tag(TagTarget::Tracks(menu.tracks.clone()), "Add to tag…"),
            Entry::item(
                format!("Edit {count} tracks…"),
                true,
                MenuAction::Edit(menu.tracks.clone()),
            ),
            Entry::Separator,
        ]
        .into_iter()
        .chain(files)
        .chain([delete])
        .collect()
    } else {
        let queue = |label, next| {
            Entry::item(
                label,
                menu.playable && can_queue,
                MenuAction::Queue {
                    source: QueueSource::Track(menu.track_id.clone()),
                    next,
                },
            )
        };
        // On the tracklist, the track is queued already: it can go instead.
        let mut entries = match menu.tracklist {
            Some(entry) => vec![Entry::item(
                "Remove from tracklist",
                entry.removable,
                MenuAction::RemoveFromTracklist {
                    version: entry.version,
                    position: entry.position,
                },
            )],
            None if has_queue => vec![queue("Play next", true), queue("Add to queue", false)],
            None => vec![queue("Play next", true)],
        };
        let album = menu.album_id.clone().map(Page::Album);
        let navigation = [("Go to album".to_owned(), album, menu.album_name.clone())]
            .into_iter()
            .chain(menu.artists.iter().map(|artist| {
                (
                    format!("Go to {}", artist.name),
                    Some(Page::Artist(artist.id.clone())),
                    artist.name.clone(),
                )
            }))
            .filter_map(|(label, page, title)| {
                let page = page.filter(|page| Some(page) != menu.row_page.as_ref())?;
                Some(Entry::item(
                    label,
                    true,
                    MenuAction::OpenDetail(page, title),
                ))
            });
        entries.push(Entry::Separator);
        let before_navigation = entries.len();
        entries.extend(navigation);
        if entries.len() > before_navigation {
            entries.push(Entry::Separator);
        }
        entries.extend([
            pick_tag(TagTarget::Track(menu.track_id.clone()), "Tags…"),
            Entry::item(
                "Edit metadata…",
                true,
                MenuAction::Edit(menu.tracks.clone()),
            ),
            Entry::Separator,
        ]);
        entries.extend(files);
        entries.push(delete);
        entries
    }
}

/// Playback availability is independent of the local download and export actions.
fn collection_queue_entries(can_queue: bool, has_queue: bool, source: QueueSource) -> Vec<Entry> {
    let queue = |label, next| {
        Entry::item(
            label,
            can_queue,
            MenuAction::Queue {
                source: source.clone(),
                next,
            },
        )
    };
    let mut entries = vec![queue("Play next", true)];
    if has_queue {
        entries.push(queue("Add to queue", false));
    }
    entries
}

/// Download and Remove from this device. `files`: of the scope, if
/// counted; else they are offered.
fn collection_file_entries(
    files: Option<&CollectionFiles>,
    scope: DownloadScope,
    name: String,
    download: &str,
) -> [Entry; 2] {
    [
        Entry::item(
            download.to_owned(),
            files
                .is_none_or(|files| files.tracks > files.local + files.downloading + files.pending),
            MenuAction::Download(scope.clone()),
        ),
        Entry::item(
            "Remove from this device",
            files.is_none_or(|files| files.local > 0),
            MenuAction::Remove { scope, name },
        ),
    ]
}

/// The entries of a menu for albums or artists: of one, or of a selection.
fn collection_entries(
    menu: &CollectionContextMenu,
    can_queue: bool,
    has_queue: bool,
    can_export: bool,
) -> Vec<Entry> {
    let collections = &menu.collections;
    let scope = collections.scope();
    let mut entries = Vec::new();
    if collections.len() > 1 {
        entries.push(Entry::Label(
            format!("{} selected", collections.count_text()).into(),
        ));
    }
    // A selection's files are not counted: its actions are all offered.
    let files = menu.files.as_ref();
    entries.extend(collection_queue_entries(
        can_queue,
        has_queue,
        collections.queue_source(),
    ));
    let edit = match collections.len() {
        1 => "Edit metadata…".to_owned(),
        _ => format!("Edit {}…", collections.count_text()),
    };
    entries.extend([
        Entry::Separator,
        Entry::item(
            "Add to tag…",
            true,
            MenuAction::PickTag {
                target: TagTarget::Collections(collections.clone()),
                position: menu.position,
            },
        ),
        Entry::item(edit, true, MenuAction::EditCollections(collections.clone())),
    ]);
    if let (Collections::Artists(ids), Some(title)) = (collections, &menu.title)
        && let [id] = ids.as_slice()
        && id.0 != "unknown-artist"
    {
        entries.push(Entry::item(
            "Rename artist…",
            true,
            MenuAction::RenameArtist(id.clone(), title.clone()),
        ));
    }
    entries.push(Entry::Separator);
    entries.extend(collection_file_entries(
        files,
        scope.clone(),
        menu.name.clone(),
        "Download",
    ));
    let can_export = can_export && files.is_none_or(|files| files.local > 0);
    entries.push(Entry::item(
        "Export…",
        can_export,
        MenuAction::Export(collections.export_scope()),
    ));
    entries.push(Entry::item(
        "Give to someone nearby",
        can_export,
        MenuAction::Share(collections.export_scope()),
    ));
    entries.extend([
        Entry::Separator,
        Entry::item(
            "Delete from library…",
            true,
            MenuAction::DeleteTracks {
                scope,
                name: menu.name.clone(),
            },
        ),
    ]);
    entries
}

fn tag_entries(
    menu: &TagContextMenu,
    can_queue: bool,
    has_queue: bool,
    can_export: bool,
) -> Vec<Entry> {
    let tag = &menu.tag;
    let name = format!("\"{}\"", tag.name);
    let mut entries =
        collection_queue_entries(can_queue, has_queue, QueueSource::Tag(tag.id.clone()));
    entries.push(Entry::Separator);
    entries.extend(collection_file_entries(
        Some(&tag.files),
        DownloadScope::Tags(vec![tag.id.clone()]),
        name.clone(),
        "Download tag",
    ));
    entries.push(Entry::item(
        "Export tag…",
        // Its tracks or its picture must be on this device.
        can_export && (tag.files.local > 0 || tag.artwork.is_some()),
        MenuAction::Export(ExportScope::Tag(tag.id.clone())),
    ));
    entries.push(Entry::item(
        "Give to someone nearby",
        can_export && tag.files.local > 0,
        MenuAction::Share(ExportScope::Tag(tag.id.clone())),
    ));
    entries.extend([
        Entry::Separator,
        Entry::item(
            "Delete tag…",
            true,
            MenuAction::DeleteTag {
                tag_id: tag.id.clone(),
                name,
            },
        ),
    ]);
    entries
}

impl TapeRoot {
    /// The right-click handler of a track row: opens the menu at the
    /// pointer, for the selection if the row is in it, else for the track.
    pub(crate) fn track_context_menu_opener(
        track: &TrackRowViewModel,
        panel_page: Option<Page>,
        cx: &mut Context<Self>,
    ) -> impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static {
        let menu = Self::track_menu_context(track);
        let blob = track.blob;
        cx.listener(move |this, event: &MouseDownEvent, window, cx| {
            let mut menu = menu.clone();
            if this.remote.device.is_some() {
                menu.playable = this.remote.connected
                    && this
                        .catalog_view
                        .availability()
                        .is_some_and(|r| blob.is_some_and(|b| r.blobs.contains(&b)));
            }
            this.show_track_menu(menu, panel_page.as_ref(), event, window, cx);
        })
    }

    pub(crate) fn open_track_context_menu(
        &mut self,
        track: &TrackRowViewModel,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut menu = Self::track_menu_context(track);
        menu.playable = self.track_playable(track);
        self.show_track_menu(menu, None, event, window, cx);
    }

    fn track_menu_context(track: &TrackRowViewModel) -> TrackContextMenuContext {
        TrackContextMenuContext {
            track_id: track.id.clone(),
            row_page: None,
            album_id: track.album_id.clone(),
            album_name: track.album.clone().unwrap_or_default(),
            artists: track.artists.clone(),
            track_title: track.title.clone(),
            tracks: Vec::new(),
            local: matches!(track.file, FileStatus::Local(_)),
            playable: matches!(track.file, FileStatus::Local(_)),
            position: Default::default(),
            download: None,
            removal: None,
            tracklist: None,
        }
    }

    /// The right-click handler of a track in the Ranking modal (duel card or
    /// ranked row): opens the track menu for this track alone.
    pub(crate) fn open_ranked_track_context_menu(
        &mut self,
        track: &tape_app::RankedTrackViewModel,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let menu = TrackContextMenuContext {
            track_id: track.id.clone(),
            row_page: None,
            album_id: Some(track.album_id.clone()),
            album_name: track.album.clone().unwrap_or_default(),
            artists: track.artists.clone(),
            track_title: track.title.clone(),
            tracks: vec![track.id.clone()],
            local: track.local,
            playable: self.remote.device.is_none() && track.local,
            position: event.position,
            download: None,
            removal: None,
            tracklist: None,
        };
        let tracks = menu.tracks.clone();
        self.open_overlay(Overlay::TrackMenu(menu), window, cx);
        self.count_menu_tracks(tracks, cx);
        cx.stop_propagation();
    }

    /// The right-click handler of a tracklist row: the menu of its track
    /// alone, whatever the library's selection.
    pub(crate) fn open_tracklist_context_menu(
        &mut self,
        position: usize,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(track) = self.tracklist_entry_at(position) else {
            return;
        };
        let mut menu = Self::track_menu_context(track);
        menu.tracks = vec![menu.track_id.clone()];
        menu.position = event.position;
        menu.tracklist = Some(TracklistMenuEntry {
            version: self.tracklist_view.version,
            position,
            removable: self.tracklist_view.head != Some(position),
        });
        let tracks = menu.tracks.clone();
        self.open_overlay(Overlay::TrackMenu(menu), window, cx);
        self.count_menu_tracks(tracks, cx);
        cx.stop_propagation();
    }

    fn show_track_menu(
        &mut self,
        mut menu: TrackContextMenuContext,
        panel_page: Option<&Page>,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let tracks = if self
            .selection
            .contains_track(&menu.track_id, panel_page.is_some())
        {
            self.selection.tracks()
        } else {
            self.clear_selection();
            vec![menu.track_id.clone()]
        };
        menu.tracks = tracks.clone();
        menu.position = event.position;
        menu.row_page = panel_page.cloned();
        self.open_overlay(Overlay::TrackMenu(menu), window, cx);
        self.count_menu_tracks(tracks, cx);
        cx.stop_propagation();
    }

    /// Counts what downloading and removing the menu's tracks would do.
    fn count_menu_tracks(&self, tracks: Vec<TrackId>, cx: &mut Context<Self>) {
        let app = self.app_shell.clone();
        cx.spawn(async move |this, cx| {
            let scope = tracks_scope(&tracks);
            let download = app.plan_download(scope.clone()).await.ok();
            let removal = app.plan_removal(scope).await.ok();
            let _ = this.update(cx, |this, cx| {
                if let Some(menu) = this.track_menu_mut().filter(|m| m.tracks == tracks) {
                    menu.download = download;
                    menu.removal = removal;
                    this.surfaces.notify(Surface::Overlay, cx);
                }
            });
        })
        .detach();
    }

    /// The right-click handler of an album card or an artist row (or, with
    /// `alone`, of a detail's cover), `page` its album or artist and `title`
    /// its name: opens the menu at the pointer (see `open_collection_menu`).
    /// The cards and rows are built outside the root's context, so it takes
    /// the root.
    pub(crate) fn collection_context_menu_opener(
        page: Page,
        title: &str,
        files: CollectionFiles,
        alone: bool,
        root: Entity<Self>,
    ) -> impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static {
        let title = title.to_owned();
        move |event, window, cx| {
            root.update(cx, |this, cx| {
                if alone {
                    let collections = Collections::of(&page);
                    this.open_collections_menu(
                        collections,
                        &title,
                        files,
                        event.position,
                        window,
                        cx,
                    );
                } else {
                    this.open_collection_menu(&page, &title, files, event.position, window, cx);
                }
            });
            cx.stop_propagation();
        }
    }

    /// Opens the menu of a card or row of a listing (`page`, called `title`,
    /// with its `files`) at `position`: for the selection if it is part of
    /// it, else for it alone.
    pub(crate) fn open_collection_menu(
        &mut self,
        page: &Page,
        title: &str,
        files: CollectionFiles,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.selection.contains(page) {
            self.clear_selection();
        }
        let collections = self.selection.collections_with(page);
        self.open_collections_menu(collections, title, files, position, window, cx);
    }

    /// Opens the menu of `collections`: several, named by their count, or
    /// one, called `title`, with its `files`. A detail's is for its album or
    /// artist alone, whatever the listing selects.
    pub(crate) fn open_collections_menu(
        &mut self,
        collections: Collections,
        title: &str,
        files: CollectionFiles,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let menu = if collections.len() > 1 {
            CollectionContextMenu {
                name: collections.count_text(),
                collections,
                title: None,
                files: None,
                position,
            }
        } else {
            CollectionContextMenu {
                collections,
                name: format!("\"{title}\""),
                title: Some(title.to_owned()),
                files: Some(files),
                position,
            }
        };
        self.open_overlay(Overlay::CollectionMenu(menu), window, cx);
    }

    /// Opens the editor on the tracks of these albums or artists, once the
    /// app has listed them.
    pub(crate) fn edit_collections(
        &mut self,
        collections: Collections,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let app = self.app_shell.clone();
        // The answer counts only in the same session, and if nothing else
        // was opened or dismissed meanwhile.
        self.last_request += 1;
        let (generation, request) = (self.ui_generation, self.last_request);
        cx.spawn_in(window, async move |this, cx| {
            let tracks = app.collections_track_ids(collections.pages()).await;
            let _ = this.update_in(cx, |this, window, cx| {
                if (this.ui_generation, this.last_request) != (generation, request) {
                    return;
                }
                match tracks {
                    Ok(tracks) => {
                        let origin = match collections {
                            Collections::Albums(ids) if ids.len() == 1 => EditorOrigin::Album,
                            Collections::Artists(mut ids)
                                if ids.len() == 1 && ids[0].0 != "unknown-artist" =>
                            {
                                EditorOrigin::ArtistTracks {
                                    artist: ids.remove(0),
                                }
                            }
                            _ => EditorOrigin::Library,
                        };
                        this.open_metadata_editor(tracks, origin, window, cx)
                    }
                    Err(error) => this.show_toast(error.to_string(), false, cx),
                }
            });
        })
        .detach();
    }

    /// The right-click handler of a tag in the sidebar.
    pub(crate) fn tag_context_menu_opener(
        tag: &TagViewModel,
        cx: &mut Context<Self>,
    ) -> impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static {
        let tag = tag.clone();
        cx.listener(move |this, event: &MouseDownEvent, window, cx| {
            this.open_tag_menu(tag.clone(), event.position, window, cx);
            cx.stop_propagation();
        })
    }

    pub(crate) fn open_tag_menu(
        &mut self,
        tag: TagViewModel,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let menu = TagContextMenu { tag, position };
        self.open_overlay(Overlay::TagMenu(menu), window, cx);
    }

    /// A menu of `entries`: an item closes it and does its action.
    fn render_menu(
        &self,
        id: &'static str,
        position: Point<Pixels>,
        entries: Vec<Entry>,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        render_context_menu(
            id,
            position,
            entries,
            cx.listener(|this, action: &MenuAction, window, cx| {
                this.close_overlay(window, cx);
                this.run_menu_action(action.clone(), window, cx);
            }),
            cx.listener(|this, _: &MouseDownEvent, window, cx| this.close_overlay(window, cx)),
        )
    }

    fn run_menu_action(&mut self, action: MenuAction, window: &mut Window, cx: &mut Context<Self>) {
        match action {
            MenuAction::OpenDetail(page, title) => {
                while !self.overlays.is_empty() {
                    self.close_overlay(window, cx);
                }
                self.open_detail(page, title, cx);
            }
            MenuAction::Queue { source, next } => {
                self.dispatch(AppCommand::Playback(if next {
                    PlaybackCommand::PlayNext(source)
                } else {
                    PlaybackCommand::AddToQueue(source)
                }));
            }
            MenuAction::Download(scope) => self.request_download(scope, window, cx),
            MenuAction::Remove { scope, name } => self.open_removal_modal(scope, name, window, cx),
            MenuAction::Export(scope) => self.export_scope(scope, cx),
            MenuAction::Share(scope) => self.share_scope(scope, window, cx),
            MenuAction::Edit(tracks) => {
                self.open_metadata_editor(tracks, EditorOrigin::Library, window, cx);
            }
            MenuAction::EditCollections(collections) => {
                self.edit_collections(collections, window, cx);
            }
            MenuAction::RenameArtist(artist, name) => {
                self.open_metadata_editor(
                    Vec::new(),
                    EditorOrigin::Artist { artist, name },
                    window,
                    cx,
                );
            }
            MenuAction::PickTag { target, position } => {
                self.open_tag_picker(target, position, window, cx)
            }
            MenuAction::DeleteTracks { scope, name } => {
                self.open_delete_tracks_modal(scope, name, window, cx);
            }
            MenuAction::DeleteTag { tag_id, name } => {
                self.open_delete_tag_modal(tag_id, name, window, cx);
            }
            MenuAction::RemoveFromTracklist { version, position } => {
                self.dispatch(AppCommand::Playback(
                    PlaybackCommand::RemoveTracklistEntry { version, position },
                ));
            }
        }
    }

    pub(crate) fn render_tag_context_menu_overlay(
        &self,
        menu: &TagContextMenu,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let available = self
            .remote_tag_count(&menu.tag.id)
            .unwrap_or(menu.tag.files.local);
        let entries = tag_entries(
            menu,
            self.tracklist_view.total_count > 0 && available > 0,
            self.tracklist_view.queue_len > 0,
            self.status_view.can_import,
        );
        self.render_menu("tag-context-menu", menu.position, entries, cx)
    }

    pub(crate) fn render_collection_context_menu_overlay(
        &self,
        menu: &CollectionContextMenu,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let available = if self.remote.device.is_some() {
            self.remote.connected
                && self
                    .catalog_view
                    .availability()
                    .is_some_and(|reports| match &menu.collections {
                        Collections::Albums(ids) => ids
                            .iter()
                            .any(|id| reports.albums.get(id).is_none_or(|count| *count > 0)),
                        Collections::Artists(ids) => ids
                            .iter()
                            .any(|id| reports.artists.get(id).is_none_or(|count| *count > 0)),
                    })
        } else {
            menu.files.is_none_or(|f| f.local > 0)
        };
        let entries = collection_entries(
            menu,
            self.tracklist_view.total_count > 0 && available,
            self.tracklist_view.queue_len > 0,
            self.status_view.can_import,
        );
        self.render_menu("collection-context-menu", menu.position, entries, cx)
    }

    pub(crate) fn render_track_context_menu_overlay(
        &self,
        menu: &TrackContextMenuContext,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let entries = track_entries(
            menu,
            self.tracklist_view.total_count > 0,
            self.tracklist_view.queue_len > 0,
            self.status_view.can_import,
        );
        self.render_menu("track-context-menu", menu.position, entries, cx)
    }
}

#[cfg(test)]
mod tests;
