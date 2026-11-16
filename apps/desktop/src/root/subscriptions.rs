//! Subscriptions of the root view to the core session, and the reset of its state when the session changes.

use std::time::Duration;

use gpui::Context;
use tape_app::{AppView, Session, SetupView, StateView, TapeMode};
use tokio::sync::watch;

use super::{TapeRoot, command_facades, initial_views};
use crate::search_list;

impl TapeRoot {
    /// Rebuild the view whenever the app core transitions to a new session
    /// (setup -> app after creating a library, library switch, error, ...), no matter
    /// which thread made the transition.
    pub(super) fn spawn_session_watch(
        mut sessions: watch::Receiver<Session>,
        cx: &mut Context<Self>,
    ) {
        cx.spawn(async move |this, cx| {
            while sessions.changed().await.is_ok() {
                let updated = this.update(cx, |this, cx| {
                    // Their tracks belong to the session that ended; late
                    // answers to it are ignored.
                    this.metadata_editor = None;
                    this.library_care = None;
                    this.ui_generation += 1;
                    let state = this.app_shell.view_state();
                    this.apply_state_snapshot(&state);
                    this.spawn_state_subscriptions(state, cx);
                    cx.notify();
                });
                if updated.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    pub(super) fn spawn_state_subscriptions(&mut self, state: StateView, cx: &mut Context<Self>) {
        // Dropping the previous session's tasks cancels them, so subscriptions
        // to a replaced state cannot keep running (and writing stale views).
        self.session_tasks.clear();
        match state {
            // Static per session: a new message is a new session.
            StateView::Loading | StateView::Error(_) => {}
            StateView::Setup(setup) => self.spawn_setup_subscriptions(setup.views, cx),
            StateView::App(app) => {
                self.spawn_app_subscriptions(app.views, cx);
            }
        }
    }

    fn spawn_setup_subscriptions(&mut self, setup: SetupView, cx: &mut Context<Self>) {
        let mut status_updates = setup.status.updates;

        self.session_tasks.push(cx.spawn(async move |this, cx| {
            loop {
                if status_updates.changed().await.is_err() {
                    break;
                }
                let next_view = status_updates.borrow().clone();
                let _ = this.update(cx, |this, cx| {
                    this.status_view = next_view;
                    this.local_error = None;
                    cx.notify();
                });
            }
        }));
    }

    fn spawn_app_subscriptions(&mut self, app: AppView, cx: &mut Context<Self>) {
        self.listening_stats_view = app.listening_stats.view;
        let mut stats_updates = app.listening_stats.updates;
        self.session_tasks.push(cx.spawn(async move |this, cx| {
            while stats_updates.changed().await.is_ok() {
                let next = stats_updates.borrow().clone();
                let _ = this.update(cx, |this, cx| {
                    this.listening_stats_view = next;
                    cx.notify();
                });
            }
        }));
        let mut player_updates = app.player.updates;
        let mut catalog_updates = app.catalog.updates;
        let mut tracklist_updates = app.tracklist.updates;
        let mut search_updates = app.search_palette.updates;
        let mut tags_updates = app.tags.updates;
        let mut track_tags_updates = app.track_tags.updates;
        let mut status_updates = app.status.updates;
        let mut library_info_updates = app.library_info.updates;
        let mut downloads_updates = app.downloads.updates;

        self.session_tasks.push(cx.spawn(async move |this, cx| {
            loop {
                if player_updates.changed().await.is_err() {
                    break;
                }

                let next_view = player_updates.borrow().clone();
                let _ = this.update(cx, |this, cx| {
                    this.player_view = next_view;
                    this.local_error = None;
                    cx.notify();
                });
            }
        }));

        // The position moves between publishes; repaint while playing.
        self.session_tasks.push(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(500))
                    .await;
                let playing = this
                    .update(cx, |this, _| {
                        this.player_view
                            .as_ref()
                            .is_some_and(|player| player.position.moving)
                    })
                    .unwrap_or(false);
                if playing {
                    let _ = this.update(cx, |_, cx| cx.notify());
                }
            }
        }));

        self.session_tasks.push(cx.spawn(async move |this, cx| {
            loop {
                if catalog_updates.changed().await.is_err() {
                    break;
                }

                let next_view = catalog_updates.borrow().clone();
                let _ = this.update(cx, |this, cx| {
                    this.catalog_view = next_view;
                    // The window asked for is loaded, or the app showed
                    // other rows on its own (a tag deleted, say): the list
                    // asks again from what is loaded now.
                    this.requested_track_rows = None;
                    this.local_error = None;

                    cx.notify();
                });
            }
        }));

        self.session_tasks.push(cx.spawn(async move |this, cx| {
            loop {
                if tracklist_updates.changed().await.is_err() {
                    break;
                }

                let next_view = tracklist_updates.borrow().clone();
                let _ = this.update(cx, |this, cx| {
                    this.tracklist_view = next_view;
                    this.local_error = None;
                    cx.notify();
                });
            }
        }));

        self.session_tasks.push(cx.spawn(async move |this, cx| {
            loop {
                if search_updates.changed().await.is_err() {
                    break;
                }

                let next_view = search_updates.borrow().clone();
                let _ = this.update(cx, |this, cx| {
                    // The answer to an older text is not shown.
                    if this.is_search_modal_open && next_view.query == this.search_draft {
                        this.search_results = next_view;
                        this.search_expanded = [false; 3];
                        this.search_selected = search_list::first_selectable(&this.search_rows());
                        this.search_scroll.scroll_to_item(0);
                        cx.notify();
                    }
                });
            }
        }));

        self.session_tasks.push(cx.spawn(async move |this, cx| {
            loop {
                if tags_updates.changed().await.is_err() {
                    break;
                }

                let next_view = tags_updates.borrow().clone();
                let _ = this.update(cx, |this, cx| {
                    this.tags_view = next_view;
                    this.local_error = None;
                    cx.notify();
                });
            }
        }));

        self.session_tasks.push(cx.spawn(async move |this, cx| {
            loop {
                if track_tags_updates.changed().await.is_err() {
                    break;
                }

                let next_view = track_tags_updates.borrow().clone();
                let _ = this.update(cx, |this, cx| {
                    this.track_tags = next_view;
                    cx.notify();
                });
            }
        }));

        self.session_tasks.push(cx.spawn(async move |this, cx| {
            loop {
                if status_updates.changed().await.is_err() {
                    break;
                }

                let next_view = status_updates.borrow().clone();
                let _ = this.update(cx, |this, cx| {
                    // The core clears the error when it starts leaving, so
                    // an error while leaving means that leaving failed.
                    if this.is_leaving_library && next_view.last_error.is_some() {
                        this.is_leaving_library = false;
                        this.leave_armed_at = None;
                    }
                    this.status_view = next_view;
                    this.local_error = None;
                    cx.notify();
                });
            }
        }));

        self.session_tasks.push(cx.spawn(async move |this, cx| {
            loop {
                if library_info_updates.changed().await.is_err() {
                    break;
                }

                let next_view = library_info_updates.borrow().clone();
                let _ = this.update(cx, |this, cx| {
                    this.library_info_view = next_view;
                    this.local_error = None;
                    cx.notify();
                });
            }
        }));

        self.session_tasks.push(cx.spawn(async move |this, cx| {
            loop {
                if downloads_updates.changed().await.is_err() {
                    break;
                }

                let next_view = downloads_updates.borrow().clone();
                let _ = this.update(cx, |this, cx| {
                    this.downloads_view = next_view;
                    this.local_error = None;
                    cx.notify();
                });
            }
        }));
    }

    fn apply_state_snapshot(&mut self, state: &StateView) {
        let (
            app_mode,
            player_view,
            catalog_view,
            tracklist_view,
            tags_view,
            status_view,
            library_info_view,
            downloads_view,
        ) = initial_views(state);

        self.app_mode = app_mode;
        if app_mode == TapeMode::App {
            self.library_setup_modal = None;
        } else {
            // Left the library (or it closed): no modal of it stays open.
            self.close_library_info_modal();
            self.is_settings_modal_open = false;
        }
        self.is_leaving_library = false;
        self.leave_armed_at = None;
        self.player_view = player_view;
        self.catalog_view = catalog_view;
        self.requested_track_rows = None;
        self.tracklist_view = tracklist_view;
        self.close_search_modal();
        self.tags_view = tags_view;
        self.status_view = status_view;
        self.library_info_view = library_info_view;
        self.downloads_view = downloads_view;
        let (app_commands, setup_commands) = command_facades(state);
        self.app_commands = app_commands;
        self.setup_commands = setup_commands;
        self.is_filter_panel_open = true;
        self.is_tracklist_panel_open = false;
        self.removal_modal = None;
        self.no_space = None;
        self.is_downloads_modal_open = false;
        self.track_tag_menu = None;
        self.track_context_menu = None;
        self.tag_context_menu = None;
        self.selected_tracks.clear();
        self.selection_anchor = None;
    }
}
