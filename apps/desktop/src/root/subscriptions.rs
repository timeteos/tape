//! Subscriptions of the root view to the core session, and the reset of its state when the session changes.

use std::time::Duration;

use gpui::Context;
use tape_app::{
    AppCommand, AppError, AppView, CatalogCommand, JoiningViewModel, OnboardingView, Session,
    StackId, StateView, TapeMode,
};
use tokio::sync::watch;

use super::scroll::ListingScroll;
use super::{Overlay, Surface, TapeRoot};
use crate::components::settings_modal::SettingsPage;

impl TapeRoot {
    /// Rebuild the view whenever the app core transitions to a new session
    /// (onboarding -> app after creating a library, library switch, error, ...), no matter
    /// which thread made the transition.
    pub(super) fn spawn_session_watch(
        mut sessions: watch::Receiver<Session>,
        cx: &mut Context<Self>,
    ) {
        cx.spawn(async move |this, cx| {
            while sessions.changed().await.is_ok() {
                let updated = this.update(cx, |this, cx| {
                    // What they show belongs to the session that ended; late
                    // answers to it are ignored.
                    this.overlays.clear();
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
        let settings = match state {
            // Static per session: a new message is a new session.
            StateView::Loading | StateView::Error(_) => return,
            StateView::Onboarding(onboarding) => {
                let settings = onboarding.views.settings.updates.clone();
                self.spawn_onboarding_subscriptions(onboarding.views, cx);
                settings
            }
            StateView::App(app) => {
                let settings = app.views.settings.updates.clone();
                self.spawn_app_subscriptions(app.views, cx);
                self.send_telemetry(cx);
                settings
            }
        };
        self.watch(
            settings,
            |this, next, cx| {
                // `all_music_group_by` is persisted by the core when switching
                // between Tracks/Albums/Artists, but no desktop view reads it.
                // Avoid triggering a full-window redraw of the outgoing view.
                let mut prev = this.settings.clone();
                prev.all_music_group_by = next.all_music_group_by;
                let visual_changed = prev != next;
                this.settings = next;
                if visual_changed {
                    cx.notify();
                }
            },
            cx,
        );
    }

    fn spawn_onboarding_subscriptions(
        &mut self,
        onboarding: OnboardingView,
        cx: &mut Context<Self>,
    ) {
        self.watch(
            onboarding.status.updates,
            |this, next_view, cx| {
                if next_view.last_error.is_some() {
                    this.pending_request = None;
                    this.pending_local_only = None;
                }
                this.status_view = next_view;
                this.local_error = None;
                cx.notify();
            },
            cx,
        );
        self.watch(
            onboarding.joining.updates,
            |this, joining, cx| {
                // Paired: the flow takes the window, and the code is done with.
                if matches!(joining, JoiningViewModel::Syncing { .. })
                    && !this.shows_onboarding_flow()
                {
                    this.overlays
                        .retain(|overlay| !matches!(overlay, Overlay::LibraryOnboarding(_)));
                }
                this.joining = joining;
                cx.notify();
            },
            cx,
        );
    }

    fn apply_queue(&mut self, queue: tape_app::TracklistViewModel) {
        if self.tracklist_view != queue {
            self.tracklist_drag
                .on_version_changed(queue.version, queue.total_count);
            self.tracklist_view = queue;
            self.requested_tracklist_page = None;
        }
    }

    fn spawn_app_subscriptions(&mut self, app: AppView, cx: &mut Context<Self>) {
        self.listening_stats_view = app.listening_stats.view;
        self.watch(
            app.listening_stats.updates,
            |this, next, cx| {
                this.listening_stats_view = next;
                this.surfaces.notify(Surface::Overlay, cx);
            },
            cx,
        );

        self.watch(
            app.ranking.updates,
            |this, next, cx| {
                this.set_ranking_view(next);
                this.surfaces.notify(Surface::Overlay, cx);
            },
            cx,
        );

        // Native media controls keep watching the local nodes. Restore their
        // latest values immediately when returning to this computer.
        let local_player = app.player.updates.clone();
        let local_queue = app.tracklist.updates.clone();
        self.watch(
            app.remote.updates,
            move |this, view, cx| {
                let switched = this.remote.device != view.status.device;
                let reconnected = view.status.connected && !this.remote.connected;
                if !switched
                    && this.remote.connected == view.status.connected
                    && (view.status.device.is_none()
                        || (this.player_view == view.player
                            && this.tracklist_view == view.tracklist))
                {
                    this.remote = view.status;
                    this.surfaces.notify(Surface::Overlay, cx);
                    return;
                }
                this.remote = view.status;
                if switched {
                    this.progress_interaction = super::ProgressInteractionState::Idle;
                    this.tracklist_drag.clear();
                }
                if this.remote.device.is_some() {
                    this.player_view = view.player;
                    this.apply_queue(view.tracklist);
                } else {
                    this.player_view = local_player.borrow().clone();
                    this.apply_queue(local_queue.borrow().clone());
                }
                if (switched || reconnected)
                    && this.is_tracklist_panel_open
                    && this.tracklist_view.head.is_some()
                {
                    this.scroll_tracklist_to_current();
                }
                this.sync_lyrics_overlay();
                cx.notify();
            },
            cx,
        );

        self.watch(
            app.player.updates,
            |this, next_view, cx| {
                if this.remote.device.is_some() {
                    return;
                }
                this.player_view = next_view;
                this.sync_lyrics_overlay();
                this.local_error = None;
                cx.notify();
            },
            cx,
        );

        // The position moves between publishes; repaint the player bar, only,
        // while playing (and the root while synced lyrics follow playback, or
        // a duel's track plays in the library window).
        self.session_tasks.push(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(500))
                    .await;
                let _ = this.update(cx, |this, cx| {
                    let playing = this
                        .player_view
                        .as_ref()
                        .is_some_and(|player| player.position.moving);
                    let duel = this.duel_preview_playing()
                        && matches!(
                            this.overlays.last(),
                            Some(Overlay::Settings(SettingsPage::Ranking))
                        );
                    if playing && this.lyrics_overlay_follows_playback() {
                        cx.notify();
                    } else {
                        if playing {
                            this.surfaces.notify(Surface::PlayerBar, cx);
                        }
                        if duel {
                            this.surfaces.notify(Surface::Overlay, cx);
                        }
                    }
                });
            }
        }));

        self.watch(
            app.catalog.updates,
            |this, next_view, cx| {
                // The selection is of the rows shown: other rows clear it.
                let switched = this.scroll.show(&next_view);
                if switched {
                    this.leave_selection_surface(false);
                    this.rails.reset();
                    this.row_motion = Default::default();
                    this.requested_rows = None;
                    this.scrub_settle = None;
                }
                let version_changed = this.catalog_view.version() != next_view.version();
                this.catalog_view = next_view;
                if !this.selection.holds(&this.catalog_view) {
                    this.clear_selection();
                }
                this.rows_arrived();
                let had_error = this.local_error.take().is_some();

                if had_error || !this.overlays.is_empty() {
                    cx.notify();
                } else {
                    this.surfaces.notify(Surface::Catalog, cx);
                    if switched || version_changed {
                        this.surfaces.notify(Surface::Sidebar, cx);
                    }
                }
            },
            cx,
        );

        // The desktop has one stack, shown for the whole session.
        self.dispatch(AppCommand::Catalog(CatalogCommand::ShowStack(
            StackId::Desktop,
        )));
        self.navigation_arrived(app.navigation.view, cx);
        self.watch(app.navigation.updates, Self::navigation_arrived, cx);
        self.detail_arrived(app.detail.view, cx);
        self.watch(app.detail.updates, Self::detail_arrived, cx);

        self.watch(
            app.tracklist.updates,
            |this, next_view, cx| {
                if this.remote.device.is_some() {
                    return;
                }
                this.apply_queue(next_view);
                this.local_error = None;
                cx.notify();
            },
            cx,
        );

        self.watch(
            app.search_palette.updates,
            |this, next_view, cx| {
                let history_changed = this.search_palette_view.history != next_view.history;
                let history_len = next_view.history.len();
                let next_query = next_view.query.clone();
                let next_results = next_view.results.clone();
                this.search_palette_view = next_view;
                if let Some(search) = this.search_mut() {
                    let text = search.input.read(cx).text().to_owned();
                    if text.is_empty() {
                        if history_changed {
                            search.selected = (history_len > 0).then_some(0);
                            search.scroll.scroll_to_item(0);
                            cx.notify();
                        }
                    } else if next_query == text {
                        let query_changed = search.query != next_query;
                        search.query = next_query;
                        search.results = next_results;
                        if query_changed {
                            search.selected = (!search.results.is_empty()).then_some(0);
                            search.scroll.scroll_to_item(0);
                        } else if let Some(selected) = search.selected
                            && selected >= search.results.len()
                        {
                            search.selected = search.results.len().checked_sub(1);
                        }
                        cx.notify();
                    }
                }
            },
            cx,
        );

        self.watch(
            app.tags.updates,
            |this, next_view, cx| {
                if this.pending_request.as_ref().is_some_and(|pending| {
                    *pending == next_view.request
                        || pending.selected_tags().is_some_and(|ids| {
                            ids.iter()
                                .any(|id| !next_view.tags.iter().any(|tag| tag.id == *id))
                        })
                }) {
                    this.pending_request = None;
                }
                if this.pending_local_only == Some(next_view.local_only) {
                    this.pending_local_only = None;
                }
                let tags_or_files_changed = this.tags_view.reported != next_view.reported
                    || this.tags_view.tags != next_view.tags
                    || this.tags_view.library_files != next_view.library_files;
                this.tags_view = next_view;
                let had_error = this.local_error.take().is_some();
                if tags_or_files_changed || had_error || !this.overlays.is_empty() {
                    cx.notify();
                } else {
                    this.surfaces.notify(Surface::Sidebar, cx);
                }
            },
            cx,
        );

        self.watch(
            app.track_tags.updates,
            |this, next_view, cx| {
                this.track_tags = next_view;
                cx.notify();
            },
            cx,
        );

        self.watch(
            app.status.updates,
            |this, next_view, cx| {
                // The core clears the error when it starts leaving, so
                // an error while leaving means that leaving failed.
                if this.is_leaving_library && next_view.last_error.is_some() {
                    this.is_leaving_library = false;
                    this.leave_armed_at = None;
                }
                if next_view.last_error.is_some() {
                    this.pending_request = None;
                    this.pending_local_only = None;
                }
                let shown = this.status_view.notice.as_ref().map(|notice| notice.id);
                if let Some(notice) = &next_view.notice
                    && shown != Some(notice.id)
                {
                    this.show_toast(notice.text.clone(), notice.warning, cx);
                }
                let share = std::mem::replace(&mut this.status_view, next_view).share;
                this.report_hidden_share(share, cx);
                // The import's popover leaves with its button: it would be
                // empty. It keeps the root's focus, so none is to move.
                if !this.shows_import_button() {
                    this.overlays
                        .retain(|overlay| !matches!(overlay, Overlay::Import(_)));
                }
                this.local_error = None;
                cx.notify();
            },
            cx,
        );

        self.watch(
            app.library_info.updates,
            |this, next_view, cx| {
                this.library_info_view = next_view;
                this.local_error = None;
                cx.notify();
            },
            cx,
        );

        self.watch(
            app.downloads.updates,
            |this, next_view, cx| {
                this.downloads_view = next_view;
                this.local_error = None;
                cx.notify();
            },
            cx,
        );
    }

    fn watch<T: Clone + 'static>(
        &mut self,
        mut updates: watch::Receiver<T>,
        apply: impl Fn(&mut Self, T, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        self.session_tasks.push(cx.spawn(async move |this, cx| {
            while updates.changed().await.is_ok() {
                let next = updates.borrow().clone();
                let _ = this.update(cx, |this, cx| apply(this, next, cx));
            }
        }));
    }

    pub(super) fn apply_state_snapshot(&mut self, state: &StateView) {
        self.remote = Default::default();
        self.player_view = None;
        self.catalog_view = Default::default();
        self.side_panel = Default::default();
        self.tracklist_view = Default::default();
        self.search_palette_view = Default::default();
        self.tags_view = Default::default();
        self.pending_request = None;
        self.pending_local_only = None;
        self.status_view = Default::default();
        self.settings = Default::default();
        self.library_info_view = Default::default();
        self.set_ranking_view(Default::default());
        self.downloads_view = Default::default();
        self.listening_stats_view = Default::default();
        self.app_commands = None;
        self.onboarding_commands = None;
        self.joining = JoiningViewModel::Idle;
        self.onboarding_step = Default::default();
        self.app_mode = match state {
            StateView::Loading => TapeMode::Loading,
            StateView::Error(error) => {
                self.status_view.last_error = Some(AppError::Failed(error.clone()));
                TapeMode::Error
            }
            StateView::Onboarding(onboarding) => {
                self.settings = onboarding.views.settings.view.clone();
                self.status_view = onboarding.views.status.view.clone();
                self.joining = onboarding.views.joining.view;
                self.onboarding_commands = Some(onboarding.commands.clone());
                TapeMode::Onboarding
            }
            StateView::App(app) => {
                self.settings = app.views.settings.view.clone();
                self.player_view = app.views.player.view.clone();
                self.catalog_view = app.views.catalog.view.clone();
                self.tracklist_view = app.views.tracklist.view.clone();
                self.remote = app.views.remote.view.status.clone();
                if self.remote.device.is_some() {
                    self.player_view = app.views.remote.view.player.clone();
                    self.tracklist_view = app.views.remote.view.tracklist.clone();
                }
                self.search_palette_view = app.views.search_palette.view.clone();
                self.tags_view = app.views.tags.view.clone();
                self.status_view = app.views.status.view.clone();
                self.library_info_view = app.views.library_info.view.clone();
                self.set_ranking_view(app.views.ranking.view.clone());
                self.downloads_view = app.views.downloads.view.clone();
                self.app_commands = Some(app.commands.clone());
                TapeMode::App
            }
        };
        self.is_leaving_library = false;
        self.leave_armed_at = None;
        self.scroll = ListingScroll::default();
        self.scroll.show(&self.catalog_view);
        self.requested_rows = None;
        self.scrub_settle = None;
        self.row_motion = Default::default();

        self.is_filter_panel_open = true;
        self.is_tracklist_panel_open = false;
        self.tracklist_drag.clear();
        self.tracklist_follows_head = true;
        self.clear_selection();
    }
}
