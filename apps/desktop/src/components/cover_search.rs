//! Artwork picker for album covers and artist photos. Opening the picker
//! starts a search. The grid previews candidates and downloads the selected
//! image on request. The same picker also accepts a local file.

use std::path::PathBuf;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    AnyElement, App, ClickEvent, Context, Div, ObjectFit, Task, Window, div, img, px, rems,
};
use tape_app::{
    ARTIST_IMAGE_SOURCES, Artwork, COVER_SOURCES, CoverCandidate, CoverSearchEvent,
    CoverSearchSummary,
};
use tape_core::ops::BlobId;

use crate::components::progress::spinner;
use crate::components::selectable_text::selectable_text;
use crate::components::ui::{
    OnClick, album_header, badge, dialog_footer, h_flex, link_button, primary_button,
    secondary_button, subscreen_header, v_flex, warning_note,
};
use crate::helpers::{list_and, tracks_text};
use crate::root::TapeRoot;
use crate::theme::theme;

const TILE_WIDTH: f32 = 140.;

/// A click handler that can serve two buttons.
pub(crate) type OnBack = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

pub(crate) struct CoverSearch {
    /// Guards a late answer: it counts only for the search that asked.
    pub(crate) id: u64,
    artist: String,
    album: Option<String>,
    /// Number of tracks in the collection shown above the grid.
    tracks: usize,
    cover: Option<Artwork>,
    current: CurrentCover,
    state: SearchState,
    /// Only grows during a search, so an index names one candidate.
    candidates: Vec<CoverCandidate>,
    selected: Option<usize>,
    /// The selected candidate's full-size cover is downloading.
    downloading: bool,
    download_error: Option<String>,
    task: Option<Task<()>>,
}

/// The current image shown in the header.
enum CurrentCover {
    None,
    /// Its size is being read, or cannot be: nothing is shown.
    Unknown,
    Size(u32, u32),
}

enum SearchState {
    Searching,
    Done(CoverSearchSummary),
    /// The search itself failed.
    Failed(String),
}

impl CoverSearch {
    /// `cover` is the album's current thumbnail; `has_cover` that it has one.
    pub(crate) fn new(
        id: u64,
        artist: String,
        album: Option<String>,
        tracks: usize,
        cover: Option<Artwork>,
        has_cover: bool,
    ) -> Self {
        Self {
            id,
            artist,
            album,
            tracks,
            cover,
            current: if has_cover {
                CurrentCover::Unknown
            } else {
                CurrentCover::None
            },
            state: SearchState::Searching,
            candidates: Vec::new(),
            selected: None,
            downloading: false,
            download_error: None,
            task: None,
        }
    }

    /// A candidate is selected and nothing is downloading.
    fn can_use(&self) -> bool {
        self.selected.is_some() && !self.downloading
    }
}

/// Where a search's answer goes.
#[derive(Clone, Copy)]
pub(crate) enum SearchOwner {
    Editor,
    Care,
}

/// What an owner passes to draw the cover screen.
pub(crate) struct CoverScreen {
    pub(crate) owner: SearchOwner,
    /// The screen it came from, and how to go back to it (`None`: not now).
    pub(crate) back_label: String,
    pub(crate) back: Option<OnBack>,
    /// Closes the whole dialog.
    pub(crate) close: OnClick,
    /// The title after the back label.
    pub(crate) title: String,
    /// `None` while an image cannot be chosen.
    pub(crate) choose: Option<OnClick>,
    /// The footer's text.
    pub(crate) summary: String,
    pub(crate) use_label: String,
    /// What "use" does, if the owner allows it now.
    pub(crate) on_use: Option<OnClick>,
    /// A failure of the owner's, under the grid.
    pub(crate) notice: Option<String>,
}

fn boxed(on_click: &OnBack) -> OnClick {
    let on_click = on_click.clone();
    Box::new(move |event, window, cx| on_click(event, window, cx))
}

fn is_low_res(width: u32, height: u32) -> bool {
    width.min(height) < tape_app::MIN_COVER_SIDE
}

impl TapeRoot {
    fn cover_search_mut(&mut self, owner: SearchOwner) -> Option<&mut CoverSearch> {
        match owner {
            SearchOwner::Editor => self.editor_mut()?.covers.as_mut(),
            SearchOwner::Care => self.care_mut()?.covers.as_mut(),
        }
    }

    /// Shows `search` in its owner and starts it; `current` is the blob of the
    /// cover the header gives the size of.
    pub(crate) fn start_cover_search(
        &mut self,
        owner: SearchOwner,
        search: CoverSearch,
        current: Option<BlobId>,
        cx: &mut Context<Self>,
    ) {
        let id = search.id;
        match owner {
            SearchOwner::Editor => {
                if let Some(editor) = self.editor_mut() {
                    editor.covers = Some(search);
                }
            }
            SearchOwner::Care => {
                if let Some(care) = self.care_mut() {
                    care.covers = Some(search);
                }
            }
        }
        self.search_covers(owner, cx);
        if let Some(blob) = current {
            self.load_current_cover_size(owner, id, blob, cx);
        }
    }

    fn load_current_cover_size(
        &mut self,
        owner: SearchOwner,
        id: u64,
        blob: BlobId,
        cx: &mut Context<Self>,
    ) {
        let app = self.app_shell.clone();
        cx.spawn(async move |this, cx| {
            let details = app.cover_details(blob).await;
            let _ = this.update(cx, |this, cx| {
                if let Ok(Some(details)) = details
                    && let Some(search) = this.cover_search_mut(owner).filter(|s| s.id == id)
                {
                    search.current = CurrentCover::Size(details.width, details.height);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Asks the app for candidates; the answers fill the search if it is still
    /// shown.
    fn search_covers(&mut self, owner: SearchOwner, cx: &mut Context<Self>) {
        let Some(search) = self.cover_search_mut(owner).filter(|s| !s.downloading) else {
            return;
        };
        search.state = SearchState::Searching;
        search.candidates.clear();
        search.selected = None;
        search.download_error = None;
        let (id, artist, album) = (search.id, search.artist.clone(), search.album.clone());
        let app = self.app_shell.clone();
        let task = cx.spawn(async move |this, cx| {
            let mut results = match app.search_cover_previews(artist, album) {
                Ok(results) => results,
                Err(error) => {
                    let _ = this.update(cx, |this, cx| {
                        if let Some(search) = this.cover_search_mut(owner).filter(|s| s.id == id) {
                            search.state = SearchState::Failed(error.to_string());
                            cx.notify();
                        }
                    });
                    return;
                }
            };
            while let Some(result) = results.recv().await {
                let keep_going = this
                    .update(cx, |this, cx| {
                        let Some(search) = this
                            .cover_search_mut(owner)
                            .filter(|s| s.id == id && !s.downloading)
                        else {
                            return false;
                        };
                        match result {
                            Ok(CoverSearchEvent::Candidate(candidate)) => {
                                search.candidates.push(*candidate);
                                search.selected.get_or_insert(0);
                            }
                            Ok(CoverSearchEvent::Done(summary)) => {
                                search.state = SearchState::Done(summary)
                            }
                            Err(error) => search.state = SearchState::Failed(error.to_string()),
                        }
                        cx.notify();
                        true
                    })
                    .unwrap_or(false);
                if !keep_going {
                    return;
                }
            }
        });
        if let Some(search) = self.cover_search_mut(owner) {
            search.task = Some(task);
        }
        cx.notify();
    }

    fn select_search_cover(&mut self, owner: SearchOwner, index: usize, cx: &mut Context<Self>) {
        if let Some(search) = self.cover_search_mut(owner).filter(|s| !s.downloading) {
            search.selected = Some(index);
            search.download_error = None;
            cx.notify();
        }
    }

    /// Downloads the full-size cover of the selected candidate, once: the
    /// search stops, and nothing else is selected meanwhile.
    pub(crate) fn download_selected_cover(
        &mut self,
        owner: SearchOwner,
        on_ready: impl FnOnce(&mut Self, PathBuf, CoverCandidate, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        let Some(search) = self.cover_search_mut(owner).filter(|s| s.can_use()) else {
            return;
        };
        let Some(candidate) = search
            .selected
            .and_then(|i| search.candidates.get(i))
            .cloned()
        else {
            return;
        };
        let id = search.id;
        search.task = None;
        if matches!(search.state, SearchState::Searching) {
            search.state = SearchState::Done(CoverSearchSummary::default());
        }
        search.downloading = true;
        search.download_error = None;
        let app = self.app_shell.clone();
        let session = app.session();
        cx.spawn(async move |this, cx| {
            let result = app.download_cover(candidate.clone()).await;
            let _ = this.update(cx, |this, cx| {
                if app.session() != session {
                    return;
                }
                let Some(search) = this.cover_search_mut(owner).filter(|s| s.id == id) else {
                    return;
                };
                search.downloading = false;
                match result {
                    Ok(path) => on_ready(this, path, candidate, cx),
                    Err(error) => search.download_error = Some(error.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// The whole screen: headers, grid, footer. It fills the room it is given.
    pub(crate) fn render_cover_screen(
        &self,
        search: &CoverSearch,
        screen: CoverScreen,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = theme();
        let CoverScreen {
            owner,
            back_label,
            back,
            close,
            title,
            choose,
            summary,
            use_label,
            on_use,
            notice,
        } = screen;
        let use_label = if search.downloading {
            "Downloading…".to_owned()
        } else {
            use_label
        };
        let footer = dialog_footer(
            Some(
                div()
                    .line_clamp(2)
                    .text_color(t.text_faint)
                    .child(summary)
                    .into_any_element(),
            ),
            [
                secondary_button("cover-cancel", "Cancel", back.as_ref().map(boxed)),
                primary_button("cover-use", use_label, on_use.filter(|_| search.can_use())),
            ],
        )
        .pt(px(12.))
        .border_t_1()
        .border_color(t.divider);

        v_flex()
            .flex_1()
            .min_h_0()
            .gap_3()
            .child(subscreen_header(
                &back_label,
                back.as_ref().map(boxed),
                &title,
                close,
            ))
            .child(
                div()
                    .id("cover-screen-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(
                        v_flex()
                            .gap_3()
                            .child(search.header())
                            .child(self.render_cover_picker(owner, search, choose, cx))
                            // Called here, not passed to `map`: its id is its call site.
                            .when_some(notice, |this, note| this.child(warning_note(note))),
                    ),
            )
            .child(footer)
            .into_any_element()
    }

    /// The status line, the grid and the attribution.
    fn render_cover_picker(
        &self,
        owner: SearchOwner,
        search: &CoverSearch,
        choose: Option<OnClick>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = theme();
        let found = search.candidates.len();
        let message = match &search.state {
            SearchState::Searching => h_flex()
                .gap_2()
                .child(spinner("cover-search-spinner", 12., t.accent))
                .child(selectable_text(
                    "cover-search-status",
                    match &search.album {
                        Some(album) => format!(
                            "Searching {} for “{} – {album}”… {found} found",
                            list_and(COVER_SOURCES.iter().map(|s| s.name())),
                            search.artist,
                        ),
                        None => format!(
                            "Searching {} for “{}”… {found} found",
                            list_and(ARTIST_IMAGE_SOURCES.iter().map(|s| s.name())),
                            search.artist,
                        ),
                    },
                ))
                .into_any_element(),
            SearchState::Done(summary) => {
                let mut text = format!("{found} found");
                for source in &summary.unreachable {
                    text.push_str(&format!(" · {} could not be reached", source.name()));
                }
                match summary.failed {
                    0 => {}
                    1 => text.push_str(" · 1 cover could not be loaded"),
                    n => text.push_str(&format!(" · {n} covers could not be loaded")),
                }
                selectable_text("cover-search-status", text).into_any_element()
            }
            SearchState::Failed(error) => div()
                .text_color(t.text_error)
                .child(selectable_text("cover-search-error", error.clone()))
                .into_any_element(),
        };
        let again: Option<OnClick> = (!search.downloading).then(|| -> OnClick {
            Box::new(cx.listener(move |this, _: &ClickEvent, _, cx| this.search_covers(owner, cx)))
        });
        // The message takes the room left and wraps; the link keeps its size.
        let status = h_flex()
            .gap_3()
            .items_start()
            .text_xs()
            .text_color(t.text_muted)
            .child(div().flex_1().min_w_0().child(message))
            .when(!matches!(search.state, SearchState::Searching), |this| {
                this.child(div().flex_none().child(link_button(
                    "cover-search-again",
                    "Search again",
                    again,
                )))
            });

        let choose_tile = v_flex()
            .id("cover-choose-file")
            .w(px(TILE_WIDTH))
            .min_h(px(180.))
            .items_center()
            .justify_center()
            .rounded_md()
            .border_1()
            .border_dashed()
            .border_color(t.border_input)
            .text_xs()
            .text_color(t.text_secondary)
            .when(choose.is_none(), |this| this.opacity(0.4))
            .when_some(choose, |this, on_click| {
                this.cursor_pointer()
                    .hover(|style| style.bg(theme().ghost_hover))
                    .on_click(move |event, window, cx| on_click(event, window, cx))
            })
            .child(div().text_xl().text_color(t.text_muted).child("+"))
            .child("Choose an image file…");
        let tiles = search
            .candidates
            .iter()
            .enumerate()
            .map(|(index, candidate)| {
                let selected = search.selected == Some(index);
                let ready = !search.downloading;
                let details = [
                    Some(candidate.source.name().to_owned()),
                    candidate.date.clone(),
                    candidate.country.clone(),
                    candidate
                        .track_count
                        .map(|count| tracks_text(count as usize)),
                ]
                .into_iter()
                .flatten()
                .filter(|part| !part.is_empty())
                .collect::<Vec<_>>()
                .join(" · ");
                v_flex()
                    .id(("cover-candidate", index))
                    .w(px(TILE_WIDTH))
                    .gap_1()
                    .p(px(6.))
                    .rounded_md()
                    .border_1()
                    .border_color(if selected { t.text_primary } else { t.border })
                    .when(selected, |this| this.bg(t.bg_active))
                    .when(ready, |this| {
                        this.cursor_pointer()
                            .hover(|style| style.bg(theme().ghost_hover))
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                this.select_search_cover(owner, index, cx)
                            }))
                    })
                    .child(
                        div()
                            .size(px(TILE_WIDTH - 14.))
                            .rounded_sm()
                            .overflow_hidden()
                            .bg(t.artwork_fallback_bg)
                            .child(
                                img(candidate.thumbnail_path.clone())
                                    .size_full()
                                    .object_fit(ObjectFit::Cover),
                            ),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_xs()
                            .text_color(t.text_secondary)
                            .child(candidate.title.clone()),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(rems(11. / 16.))
                            .text_color(t.text_muted)
                            .child(details),
                    )
                    .child(h_flex().child(size_badge(candidate.size)))
            });

        v_flex()
            .gap_3()
            .child(status)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_3()
                    .child(choose_tile)
                    .children(tiles),
            )
            .children(search.download_error.as_ref().map(|error| {
                div()
                    .text_xs()
                    .text_color(t.text_error)
                    .child(selectable_text(
                        "cover-download-error",
                        format!("Download failed: {error}"),
                    ))
            }))
            .child(
                div()
                    .text_size(rems(11. / 16.))
                    .text_color(t.text_faint)
                    .child(selectable_text(
                        "cover-search-attribution",
                        if search.album.is_some() {
                            format!(
                                "Only the artist and album are sent. Covers from {}.",
                                list_and(COVER_SOURCES.iter().map(|s| s.credit()))
                            )
                        } else {
                            format!(
                                "Only the artist name is sent. Photos from {}.",
                                list_and(ARTIST_IMAGE_SOURCES.iter().map(|s| s.artist_credit()))
                            )
                        },
                    )),
            )
            .into_any_element()
    }
}

impl CoverSearch {
    /// The collection and its current image dimensions.
    fn header(&self) -> Div {
        let t = theme();
        let current = match self.current {
            CurrentCover::Unknown => None,
            CurrentCover::None => Some(
                div()
                    .text_xs()
                    .text_color(t.text_muted)
                    .child(if self.album.is_some() {
                        "No cover"
                    } else {
                        "No photo"
                    })
                    .into_any_element(),
            ),
            CurrentCover::Size(width, height) => Some(if is_low_res(width, height) {
                badge(format!("{width} × {height} · low resolution"), t.warning)
            } else {
                badge(format!("{width} × {height}"), t.text_secondary)
            }),
        };
        album_header(
            self.cover.as_ref(),
            self.album.clone().unwrap_or_else(|| self.artist.clone()),
            match &self.album {
                Some(_) => format!("{} · {}", self.artist, tracks_text(self.tracks)),
                None => tracks_text(self.tracks),
            },
            current.map(|current| {
                v_flex()
                    .flex_none()
                    .items_end()
                    .gap_1()
                    .child(div().text_xs().text_color(t.text_muted).child(
                        if self.album.is_some() {
                            "Current cover"
                        } else {
                            "Current photo"
                        },
                    ))
                    .child(current)
                    .into_any_element()
            }),
        )
    }
}

/// The pixels a candidate gives, flagged when low.
fn size_badge(size: Option<(u32, u32)>) -> AnyElement {
    let t = theme();
    match size {
        Some((width, height)) => badge(
            format!("{width} × {height}"),
            if is_low_res(width, height) {
                t.warning
            } else {
                t.text_secondary
            },
        ),
        None => div()
            .text_size(rems(11. / 16.))
            .text_color(t.text_muted)
            .child("size unknown")
            .into_any_element(),
    }
}
