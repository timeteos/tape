//! What is shown over the window: the stack of overlays, how one opens and
//! closes, and what Escape does.

use gpui::{
    AnyElement, Context, Entity, Focusable, Pixels, Point, ScrollHandle, Subscription, Window,
};
use tape_app::{AppCommand, DownloadPlan, FileCommand, PlaybackCommand, SearchResultViewModel};
use tape_core::TrackId;

use super::{
    CollectionContextMenu, ImportState, TagContextMenu, TagPicker, TapeRoot,
    TrackContextMenuContext,
};
use crate::Dismiss;
use crate::components::artist_image_fill::ArtistImageFill;
use crate::components::bug_report_modal::BugReportModal;
use crate::components::confirmation::Confirmation;
use crate::components::cover_viewer::CoverViewer;
use crate::components::library_care::LibraryCare;
use crate::components::lyrics_modal::LyricsModal;
use crate::components::metadata_editor::{EditorOrigin, MetadataEditor};
use crate::components::output_menu::OutputMenu;
use crate::components::removal_modal::RemovalModal;
use crate::components::settings_modal::SettingsPage;
use crate::components::share_modal::ShareModal;
use crate::components::text_input::TextInput;

/// What is shown over the window, bottom to top. Only the last one takes input.
pub(crate) enum Overlay {
    Search(SearchPalette),
    NewTag(NewTag),
    Settings(SettingsPage),
    ConfirmFilesDir(std::path::PathBuf),
    /// The downloads' popover, at this point under the header.
    Downloads(Point<Pixels>),
    /// The import's popover, at this point under the header.
    Import(Point<Pixels>),
    LibraryOnboarding(LibraryOnboarding),
    Removal(RemovalModal),
    /// Asking to delete from the library, or a tag.
    Confirm(Confirmation),
    /// A download refused for the space it needs.
    NoSpace(DownloadPlan),
    Care(LibraryCare),
    Editor(MetadataEditor),
    ArtistImageFill(ArtistImageFill),
    TagPicker(TagPicker),
    TrackMenu(TrackContextMenuContext),
    CollectionMenu(CollectionContextMenu),
    TagMenu(TagContextMenu),
    OutputMenu(OutputMenu),
    /// An album's cover at full size.
    Cover(CoverViewer),
    /// The playing track's embedded lyrics.
    Lyrics(LyricsModal),
    BugReport(BugReportModal),
    /// Sharing music with another device, or receiving it.
    Share(ShareModal),
}

pub(crate) struct SearchPalette {
    pub(crate) input: Entity<TextInput>,
    /// The query that `results` answers; empty input shows
    /// `TapeRoot::search_palette_view.history`.
    pub(crate) query: String,
    pub(crate) results: Vec<SearchResultViewModel>,
    /// The selected row of the currently shown list.
    pub(crate) selected: Option<usize>,
    pub(crate) scroll: ScrollHandle,
    pub(crate) _subscription: Subscription,
}

pub(crate) struct NewTag {
    pub(crate) track_id: Option<TrackId>,
    pub(crate) input: Entity<TextInput>,
}

/// What the onboarding screen's buttons open (`LibraryOnboardingModal`), with the input
/// each needs.
pub(crate) enum LibraryOnboarding {
    /// The library's name.
    Create(Entity<TextInput>),
    /// The pairing code; the subscriptions distribute input across the three blocks.
    Join {
        inputs: [Entity<TextInput>; 3],
        _subscriptions: [Subscription; 3],
    },
    Import,
}

impl Overlay {
    pub(crate) fn is_menu(&self) -> bool {
        matches!(
            self,
            Self::TagPicker(_)
                | Self::Downloads(_)
                | Self::Import(_)
                | Self::TrackMenu(_)
                | Self::CollectionMenu(_)
                | Self::TagMenu(_)
                | Self::OutputMenu(_)
        )
    }

    /// Whether it opens over what is shown instead of replacing it: a menu,
    /// the files-folder confirmation over Settings, and the editor opened from
    /// Library care, which stays under it.
    fn opens_over(&self) -> bool {
        self.is_menu()
            || matches!(self, Self::ConfirmFilesDir(_))
            || matches!(self, Self::ArtistImageFill(fill) if fill.from_care)
            || matches!(self, Self::Editor(editor) if matches!(editor.origin, EditorOrigin::CareYear(_)))
    }
}

/// Puts `overlay` on the stack and returns what left it: a menu on top never
/// stays under another overlay, and a modal replaces all the others.
fn push(stack: &mut Vec<Overlay>, overlay: Overlay) -> Vec<Overlay> {
    let mut left = Vec::new();
    if stack.last().is_some_and(Overlay::is_menu) {
        left.extend(stack.pop());
    }
    if !overlay.opens_over() {
        left.append(stack);
    }
    stack.push(overlay);
    left
}

/// The state of the topmost overlay of a kind, to read (`get`) or change
/// (`get_mut`).
macro_rules! accessors {
    ($($get:ident: $variant:ident($ty:ty);)*) => {
        impl TapeRoot {$(
            pub(crate) fn $get(&self) -> Option<&$ty> {
                self.overlays.iter().rev().find_map(|overlay| match overlay {
                    Overlay::$variant(state) => Some(state),
                    _ => None,
                })
            }
        )*}
    };
    (mut $($get_mut:ident: $variant:ident($ty:ty);)*) => {
        impl TapeRoot {$(
            pub(crate) fn $get_mut(&mut self) -> Option<&mut $ty> {
                self.overlays.iter_mut().rev().find_map(|overlay| match overlay {
                    Overlay::$variant(state) => Some(state),
                    _ => None,
                })
            }
        )*}
    };
}

accessors! {
    search: Search(SearchPalette);
    new_tag: NewTag(NewTag);
    care: Care(LibraryCare);
    editor: Editor(MetadataEditor);
    tag_picker: TagPicker(TagPicker);
    output_menu: OutputMenu(OutputMenu);
    lyrics_modal: Lyrics(LyricsModal);
    share_modal: Share(ShareModal);
}

accessors! { mut
    search_mut: Search(SearchPalette);
    removal_mut: Removal(RemovalModal);
    confirm_mut: Confirm(Confirmation);
    care_mut: Care(LibraryCare);
    editor_mut: Editor(MetadataEditor);
    artist_image_fill_mut: ArtistImageFill(ArtistImageFill);
    track_menu_mut: TrackMenu(TrackContextMenuContext);
    output_menu_mut: OutputMenu(OutputMenu);
    share_modal_mut: Share(ShareModal);
    cover_viewer_mut: Cover(CoverViewer);
    lyrics_modal_mut: Lyrics(LyricsModal);
    bug_report_mut: BugReport(BugReportModal);
}

impl TapeRoot {
    pub(crate) fn open_overlay(
        &mut self,
        overlay: Overlay,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.last_request += 1;
        for left in push(&mut self.overlays, overlay) {
            self.closed(left);
        }
        self.focus_top(window, cx);
        cx.notify();
    }

    /// Closes the top overlay and gives the keys back to what is under it.
    pub(crate) fn close_overlay(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(left) = self.overlays.pop() {
            self.closed(left);
        }
        self.focus_top(window, cx);
        cx.notify();
    }

    /// What closing an overlay leaves to do.
    fn closed(&mut self, overlay: Overlay) {
        match overlay {
            Overlay::OutputMenu(_) => {
                self.dispatch(AppCommand::PlayerPicker(false));
            }
            // The failures it showed are seen.
            Overlay::Downloads(_) => {
                self.dispatch(AppCommand::Files(FileCommand::ClearDownloadFailures));
            }
            Overlay::Settings(page) => {
                self.files_dir_error = None;
                self.telemetry_preview = None;
                self.leave_armed_at = None;
                if page == SettingsPage::Ranking {
                    self.stop_duel_preview();
                }
            }
            Overlay::LibraryOnboarding(
                LibraryOnboarding::Create(_) | LibraryOnboarding::Join { .. },
            ) => {
                self.local_error = None;
                self.status_view.last_error = None;
            }
            Overlay::LibraryOnboarding(LibraryOnboarding::Import) => {
                self.ui_generation += 1;
                self.import_state = ImportState::Idle;
            }
            Overlay::Share(_) => self.share_modal_closed(),
            _ => {}
        }
    }

    /// The input of the top overlay takes the keys; else its own focus, else
    /// the root.
    pub(crate) fn focus_top(&self, window: &mut Window, cx: &mut Context<Self>) {
        let handle = match self.overlays.last() {
            Some(Overlay::Search(search)) => search.input.read(cx).focus_handle(cx),
            Some(Overlay::NewTag(tag)) => tag.input.read(cx).focus_handle(cx),
            Some(Overlay::LibraryOnboarding(LibraryOnboarding::Create(input))) => {
                input.read(cx).focus_handle(cx)
            }
            Some(Overlay::LibraryOnboarding(LibraryOnboarding::Join { inputs, .. })) => {
                inputs[0].read(cx).focus_handle(cx)
            }
            Some(Overlay::Care(care)) => care.focus_handle.clone(),
            Some(Overlay::Share(ShareModal {
                code: Some(code), ..
            })) if self.status_view.share.is_none() => code.input.read(cx).focus_handle(cx),
            Some(Overlay::BugReport(report)) => report.title.read(cx).focus_handle(cx),
            _ => self.focus_handle.clone(),
        };
        handle.focus(window, cx);
    }

    /// Escape: answers the playback confirmation first, then asks the top
    /// overlay (the editor and Library care keep their own steps), else
    /// clears the visible selection before going back in the side panel.
    pub(crate) fn dismiss(&mut self, _: &Dismiss, window: &mut Window, cx: &mut Context<Self>) {
        self.last_request += 1;
        if let Some(request_id) = self.tracklist_view.replacement {
            self.dispatch(AppCommand::Playback(
                PlaybackCommand::ConfirmTracklistReplacement {
                    request_id,
                    replace: false,
                },
            ));
        } else {
            match self.overlays.last() {
                Some(Overlay::Editor(_)) => self.cancel_edit(window, cx),
                Some(Overlay::Care(_)) => self.care_back(window, cx),
                Some(_) => self.close_overlay(window, cx),
                None => {
                    let selection_visible = self.is_selection_visible();
                    self.clear_selection();
                    if !selection_visible && self.has_panel_pages() {
                        self.panel_back(cx);
                    }
                }
            }
        }
        cx.notify();
    }

    /// Each overlay under its own `render_*`.
    pub(crate) fn render_overlay(
        &self,
        overlay: &Overlay,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match overlay {
            Overlay::Search(search) => self.render_search_modal(search, window, cx),
            Overlay::NewTag(tag) => self.render_new_tag_modal(tag, cx),
            Overlay::Settings(page) => self.render_settings_modal(*page, cx),
            Overlay::ConfirmFilesDir(target) => self.render_files_dir_modal(target, cx),
            Overlay::Downloads(position) => self.render_downloads_popover(*position, cx),
            Overlay::Import(position) => self.render_import_popover(*position, cx),
            Overlay::LibraryOnboarding(onboarding) => {
                self.render_library_onboarding_modal(onboarding, cx)
            }
            Overlay::Removal(modal) => self.render_removal_modal(modal, cx),
            Overlay::Confirm(confirmation) => self.render_confirmation_modal(confirmation, cx),
            Overlay::NoSpace(plan) => self.render_no_space_modal(plan.clone(), cx),
            Overlay::Care(care) => self.render_library_care(care, cx),
            Overlay::Editor(editor) => self.render_metadata_editor(editor, cx),
            Overlay::ArtistImageFill(fill) => self.render_artist_image_fill(fill, cx),
            Overlay::TagPicker(menu) => self.render_tag_picker_overlay(menu, cx),
            Overlay::TrackMenu(menu) => self.render_track_context_menu_overlay(menu, cx),
            Overlay::CollectionMenu(menu) => self.render_collection_context_menu_overlay(menu, cx),
            Overlay::TagMenu(menu) => self.render_tag_context_menu_overlay(menu, cx),
            Overlay::OutputMenu(menu) => self.render_output_menu_overlay(menu, cx),
            Overlay::Cover(viewer) => self.render_cover_viewer(viewer, cx),
            Overlay::Lyrics(modal) => self.render_lyrics_modal(modal, cx),
            Overlay::BugReport(modal) => self.render_bug_report_modal(modal, cx),
            Overlay::Share(modal) => self.render_share_modal(modal, window, cx),
        }
    }
}

#[cfg(test)]
mod tests;
