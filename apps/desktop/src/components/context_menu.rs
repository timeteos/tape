use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    Anchor, App, ClickEvent, Context, MouseButton, MouseDownEvent, Pixels, Point, SharedString,
    Window, anchored, div, px,
};
use tape_app::{
    AppCommand, DownloadPlan, DownloadScope, FileStatus, PlaybackCommand, QueueSource, RemovalPlan,
    TagViewModel, TrackRowViewModel,
};
use tape_core::TrackId;

use crate::components::metadata_editor::EditorOrigin;
use crate::helpers::format_bytes;
use crate::helpers::tracks_text;
use crate::root::{TagContextMenu, TapeRoot, TrackContextMenuContext};
use crate::theme::theme;

type Handler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// One line of a context menu.
pub(crate) enum Entry {
    Item {
        label: SharedString,
        /// A disabled item is muted and does nothing.
        enabled: bool,
        handler: Handler,
    },
    Separator,
}

impl Entry {
    pub(crate) fn item(
        label: impl Into<SharedString>,
        enabled: bool,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self::Item {
            label: label.into(),
            enabled,
            handler: Box::new(handler),
        }
    }
}

/// A Zed-style context menu at `position`, kept inside the window. It sits
/// on a full-window backdrop that swallows clicks; a click on it calls
/// `on_dismiss`.
pub(crate) fn render_context_menu(
    id: &'static str,
    position: Point<Pixels>,
    entries: Vec<Entry>,
    on_dismiss: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
) -> gpui::AnyElement {
    let t = theme();
    let on_dismiss = Rc::new(on_dismiss);
    let dismiss_left = on_dismiss.clone();
    let dismiss_right = on_dismiss;

    let menu = div()
        .id(id)
        .min_w(px(180.))
        .p(px(4.))
        .occlude()
        .bg(t.bg_surface)
        .border_1()
        .border_color(t.border_modal)
        .rounded_lg()
        .shadow_lg()
        .flex()
        .flex_col()
        .children(entries.into_iter().enumerate().map(|(index, entry)| {
            match entry {
                Entry::Separator => div()
                    .my_1()
                    .h(px(1.))
                    .w_full()
                    .bg(t.divider)
                    .into_any_element(),
                Entry::Item {
                    label,
                    enabled,
                    handler,
                } => div()
                    .id((id, index))
                    .h(px(24.))
                    .px(px(6.))
                    .rounded_sm()
                    .flex()
                    .items_center()
                    .text_size(px(13.))
                    .child(label)
                    .when(enabled, |this| {
                        this.cursor_pointer()
                            .text_color(t.text_primary)
                            .hover(|style| style.bg(theme().ghost_hover))
                            .active(|style| style.bg(theme().ghost_selected))
                            .on_click(move |event, window, cx| {
                                cx.stop_propagation();
                                handler(event, window, cx);
                            })
                    })
                    .when(!enabled, |this| this.text_color(t.text_muted))
                    .into_any_element(),
            }
        }));

    div()
        .absolute()
        .top_0()
        .left_0()
        .right_0()
        .bottom_0()
        .child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .bottom_0()
                .occlude()
                .on_mouse_down(MouseButton::Left, move |event, window, cx| {
                    dismiss_left(event, window, cx)
                })
                .on_mouse_down(MouseButton::Right, move |event, window, cx| {
                    dismiss_right(event, window, cx)
                }),
        )
        .child(
            anchored()
                .position(position)
                .anchor(Anchor::TopLeft)
                .snap_to_window_with_margin(px(8.))
                .child(menu),
        )
        .into_any_element()
}

/// The scope of a few tracks: one track alone is `Track` (a missing file
/// is downloaded again).
pub(crate) fn tracks_scope(tracks: &[TrackId]) -> DownloadScope {
    match tracks {
        [track] => DownloadScope::Track(track.clone()),
        tracks => DownloadScope::Tracks(tracks.to_vec()),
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
        _ => ("Remove from this device".to_owned(), false),
    }
}

impl TapeRoot {
    /// The right-click handler of a track row: opens the menu at the
    /// pointer, for the selection if the row is in it, else for the track.
    pub(crate) fn track_context_menu_opener(
        track: &TrackRowViewModel,
        cx: &mut Context<Self>,
    ) -> impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static {
        let track_id = track.id.clone();
        let track_title = track.title.clone();
        // Only a track whose file is on this device can be played or queued.
        let playable = matches!(track.file, FileStatus::Local(_));
        cx.listener(move |this, event: &MouseDownEvent, _, cx| {
            this.track_tag_menu = None;
            this.tag_context_menu = None;
            let tracks = if this.selected_tracks.contains(&track_id) {
                this.selected_tracks.clone()
            } else {
                this.selected_tracks.clear();
                this.selection_anchor = None;
                vec![track_id.clone()]
            };
            this.track_context_menu = Some(TrackContextMenuContext {
                track_id: track_id.clone(),
                track_title: track_title.clone(),
                tracks: tracks.clone(),
                playable,
                position: event.position,
                download: None,
                removal: None,
            });
            this.count_menu_tracks(tracks, cx);
            cx.stop_propagation();
            cx.notify();
        })
    }

    /// Counts what downloading and removing the menu's tracks would do.
    fn count_menu_tracks(&self, tracks: Vec<TrackId>, cx: &mut Context<Self>) {
        let app = self.app_shell.clone();
        cx.spawn(async move |this, cx| {
            let scope = tracks_scope(&tracks);
            let download = app.plan_download(scope.clone()).await.ok();
            let removal = app.plan_removal(scope).await.ok();
            let _ = this.update(cx, |this, cx| {
                if let Some(menu) =
                    (this.track_context_menu.as_mut()).filter(|m| m.tracks == tracks)
                {
                    menu.download = download;
                    menu.removal = removal;
                    cx.notify();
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
        cx.listener(move |this, event: &MouseDownEvent, _, cx| {
            this.track_tag_menu = None;
            this.track_context_menu = None;
            this.tag_context_menu = Some(TagContextMenu {
                tag: tag.clone(),
                position: event.position,
            });
            cx.stop_propagation();
            cx.notify();
        })
    }

    pub(crate) fn render_tag_context_menu_overlay(
        &self,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let Some(menu) = self.tag_context_menu.clone() else {
            return div().into_any_element();
        };
        let files = menu.tag.files;
        let scope = DownloadScope::Tags(vec![menu.tag.id.clone()]);
        let download = {
            let scope = scope.clone();
            cx.listener(move |this, _: &ClickEvent, _, cx| {
                this.tag_context_menu = None;
                this.request_download(scope.clone(), cx);
                cx.notify();
            })
        };
        let remove = {
            let name = format!("\"{}\"", menu.tag.name);
            cx.listener(move |this, _: &ClickEvent, _, cx| {
                this.open_removal_modal(scope.clone(), name.clone(), cx);
                cx.notify();
            })
        };
        let missing = files.tracks > files.local + files.downloading;
        render_context_menu(
            "tag-context-menu",
            menu.position,
            vec![
                Entry::item(
                    "Play next",
                    files.local > 0 && self.tracklist_view.total_count > 0,
                    {
                        let id = menu.tag.id.clone();
                        cx.listener(move |this, _, _, cx| {
                            this.tag_context_menu = None;
                            this.dispatch(AppCommand::Playback(PlaybackCommand::PlayNext(
                                QueueSource::Tag(id.clone()),
                            )));
                            cx.notify();
                        })
                    },
                ),
                Entry::item(
                    "Add to queue",
                    files.local > 0 && self.tracklist_view.total_count > 0,
                    {
                        let id = menu.tag.id.clone();
                        cx.listener(move |this, _, _, cx| {
                            this.tag_context_menu = None;
                            this.dispatch(AppCommand::Playback(PlaybackCommand::AddToQueue(
                                QueueSource::Tag(id.clone()),
                            )));
                            cx.notify();
                        })
                    },
                ),
                Entry::item("Download tag", missing, download),
                Entry::item("Edit…", true, {
                    let tag = menu.tag.clone();
                    cx.listener(move |this, _, window, cx| {
                        this.open_tag_editor(tag.clone(), window, cx);
                    })
                }),
                Entry::item("Remove from this device", files.local > 0, remove),
            ],
            cx.listener(|this, _: &MouseDownEvent, _, cx| {
                this.tag_context_menu = None;
                cx.notify();
            }),
        )
    }

    pub(crate) fn render_track_context_menu_overlay(
        &self,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let Some(menu) = self.track_context_menu.clone() else {
            return div().into_any_element();
        };
        let playable = menu.playable;

        let play = {
            let track_id = menu.track_id.clone();
            cx.listener(move |this, _: &ClickEvent, _, cx| {
                this.track_context_menu = None;
                this.activate_track_from_view(track_id.clone());
                cx.notify();
            })
        };
        let play_next = {
            let track_id = menu.track_id.clone();
            cx.listener(move |this, _: &ClickEvent, _, cx| {
                this.track_context_menu = None;
                this.dispatch(AppCommand::Playback(PlaybackCommand::PlayNext(
                    QueueSource::Track(track_id.clone()),
                )));
                cx.notify();
            })
        };
        let add_to_queue = {
            let track_id = menu.track_id.clone();
            cx.listener(move |this, _: &ClickEvent, _, cx| {
                this.track_context_menu = None;
                this.dispatch(AppCommand::Playback(PlaybackCommand::AddToQueue(
                    QueueSource::Track(track_id.clone()),
                )));
                cx.notify();
            })
        };
        let tags = {
            let menu = menu.clone();
            cx.listener(move |this, _: &ClickEvent, _, cx| {
                this.track_context_menu = None;
                this.open_track_tag_menu(
                    menu.track_id.clone(),
                    menu.track_title.clone(),
                    menu.position,
                );
                cx.notify();
            })
        };

        let scope = tracks_scope(&menu.tracks);
        let (download_label, can_download) = download_entry(menu.download.as_ref());
        let download = {
            let scope = scope.clone();
            cx.listener(move |this, _: &ClickEvent, _, cx| {
                this.track_context_menu = None;
                this.request_download(scope.clone(), cx);
                cx.notify();
            })
        };
        let (removal_label, can_remove) = removal_entry(menu.removal.as_ref());
        let remove = {
            let name = match menu.tracks.len() {
                1 => format!("\"{}\"", menu.track_title),
                count => format!("{count} tracks"),
            };
            cx.listener(move |this, _: &ClickEvent, _, cx| {
                this.open_removal_modal(scope.clone(), name.clone(), cx);
                cx.notify();
            })
        };
        let edit = {
            let tracks = menu.tracks.clone();
            cx.listener(move |this, _: &ClickEvent, window, cx| {
                this.track_context_menu = None;
                this.open_metadata_editor(tracks.clone(), EditorOrigin::Library, window, cx);
                cx.notify();
            })
        };
        let files = [
            Entry::item(download_label, can_download, download),
            Entry::item(removal_label, can_remove, remove),
        ];
        let entries: Vec<Entry> = if menu.tracks.len() > 1 {
            let header = format!("{} tracks selected", menu.tracks.len());
            let edit_label = format!("Edit {} tracks…", menu.tracks.len());
            [
                Entry::item(header, false, |_, _, _| {}),
                Entry::item(edit_label, true, edit),
                Entry::Separator,
            ]
            .into_iter()
            .chain(files)
            .collect()
        } else {
            vec![
                Entry::item("Play", playable, play),
                Entry::item(
                    "Play next",
                    playable && self.tracklist_view.total_count > 0,
                    play_next,
                ),
                Entry::item(
                    "Add to queue",
                    playable && self.tracklist_view.total_count > 0,
                    add_to_queue,
                ),
                Entry::Separator,
            ]
            .into_iter()
            .chain(files)
            .chain([
                Entry::Separator,
                Entry::item("Edit metadata…", true, edit),
                Entry::item("Tags…", true, tags),
            ])
            .collect()
        };

        render_context_menu(
            "track-context-menu",
            menu.position,
            entries,
            cx.listener(|this, _: &MouseDownEvent, _, cx| {
                this.track_context_menu = None;
                cx.notify();
            }),
        )
    }
}

#[cfg(test)]
mod tests;
