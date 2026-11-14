//! Cover candidates from MusicBrainz and the Cover Art Archive, searched
//! by the app on an explicit click only; used by the metadata editor
//! ("Find online…") and by Library care's missing covers.

use std::rc::Rc;

use gpui::prelude::*;
use gpui::{AnyElement, App, ObjectFit, Window, div, img, px};
use tape_app::CoverCandidate;

use crate::components::form::{OnClick, link_button, primary_button, secondary_button};
use crate::components::progress_ring::spinner;
use crate::root::TapeRoot;
use crate::theme::theme;

/// What "Use this cover" does with the candidate at that index.
pub(crate) type OnUse = Rc<dyn Fn(usize, &CoverCandidate, &mut Window, &mut App)>;

pub(crate) struct CoverSearch {
    /// Guards a late answer: it counts only for the search that asked.
    pub(crate) id: u64,
    pub(crate) artist: String,
    pub(crate) album: String,
    pub(crate) state: SearchState,
    /// Only grows during a search, so an index names one candidate.
    candidates: Vec<CoverCandidate>,
    /// The candidate whose full-size cover is downloading.
    downloading: Option<usize>,
    /// The candidate whose download failed last, and why.
    download_error: Option<(usize, String)>,
    task: Option<gpui::Task<()>>,
}

pub(crate) enum SearchState {
    /// Nothing sent yet: the screen says what a search sends.
    NotSearched,
    Searching,
    Found,
    /// Ended by choosing a candidate: more may exist.
    Stopped,
    Failed(String),
}

impl CoverSearch {
    pub(crate) fn new(id: u64, artist: String, album: String) -> Self {
        Self {
            id,
            artist,
            album,
            state: SearchState::NotSearched,
            candidates: Vec::new(),
            downloading: None,
            download_error: None,
            task: None,
        }
    }
}

/// Where a search's answer goes.
#[derive(Clone, Copy)]
pub(crate) enum SearchOwner {
    Editor,
    Care,
}

impl TapeRoot {
    fn cover_search_mut(&mut self, owner: SearchOwner) -> Option<&mut CoverSearch> {
        match owner {
            SearchOwner::Editor => self.metadata_editor.as_mut()?.covers.as_mut(),
            SearchOwner::Care => self.library_care.as_mut()?.covers.as_mut(),
        }
    }

    /// Asks the app for candidates; the answer replaces the search's state
    /// if that search is still shown.
    pub(crate) fn search_covers(&mut self, owner: SearchOwner, cx: &mut gpui::Context<Self>) {
        let Some(search) = self.cover_search_mut(owner) else {
            return;
        };
        if matches!(search.state, SearchState::Searching) || search.downloading.is_some() {
            return;
        }
        search.state = SearchState::Searching;
        search.candidates.clear();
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
                            .filter(|s| s.id == id && s.downloading.is_none())
                        else {
                            return false;
                        };
                        match result {
                            Ok(candidate) => search.candidates.push(candidate),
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
            let _ = this.update(cx, |this, cx| {
                if let Some(search) = this.cover_search_mut(owner).filter(|s| s.id == id) {
                    if matches!(search.state, SearchState::Searching) {
                        search.state = SearchState::Found;
                    }
                    cx.notify();
                }
            });
        });
        if let Some(search) = self.cover_search_mut(owner) {
            search.task = Some(task);
        }
        cx.notify();
    }

    /// Downloads the full-size cover of the candidate at `index`, once:
    /// the search stops, and other choices wait for this one.
    pub(crate) fn download_search_cover(
        &mut self,
        owner: SearchOwner,
        index: usize,
        on_ready: impl FnOnce(&mut Self, std::path::PathBuf, &mut gpui::Context<Self>) + 'static,
        cx: &mut gpui::Context<Self>,
    ) {
        let Some(search) = self
            .cover_search_mut(owner)
            .filter(|s| s.downloading.is_none())
        else {
            return;
        };
        let Some(candidate) = search.candidates.get(index).cloned() else {
            return;
        };
        let id = search.id;
        search.task = None;
        if matches!(search.state, SearchState::Searching) {
            search.state = SearchState::Stopped;
        }
        search.downloading = Some(index);
        search.download_error = None;
        let app = self.app_shell.clone();
        let session = app.session();
        cx.spawn(async move |this, cx| {
            let result = app.download_cover(candidate).await;
            let _ = this.update(cx, |this, cx| {
                if app.session() != session {
                    return;
                }
                let Some(search) = this.cover_search_mut(owner).filter(|s| s.id == id) else {
                    return;
                };
                search.downloading = None;
                match result {
                    Ok(path) => on_ready(this, path, cx),
                    Err(error) => search.download_error = Some((index, error.to_string())),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}

/// The search screen's body: what is sent, the candidates, attribution.
/// `on_use` gets the candidate chosen.
pub(crate) fn render_cover_search(
    search: &CoverSearch,
    on_search: OnClick,
    on_use: OnUse,
) -> AnyElement {
    let t = theme();
    let query = format!("\"{} – {}\"", search.artist, search.album);
    let intro = div()
        .flex()
        .items_center()
        .gap_2()
        .child(
            div()
                .flex_1()
                .text_size(px(12.))
                .text_color(t.text_muted)
                .child(format!(
                    "Searches MusicBrainz for {query}. Nothing else about your library is sent."
                )),
        )
        .child(match search.state {
            SearchState::NotSearched => {
                primary_button("cover-search", "Search MusicBrainz", Some(on_search))
            }
            SearchState::Searching => secondary_button("cover-search", "Searching…", None),
            _ => secondary_button(
                "cover-search",
                "Search again",
                search.downloading.is_none().then_some(on_search),
            ),
        });

    let found = search.candidates.len();
    let plural = if found == 1 { "" } else { "s" };
    let status = match search.state {
        SearchState::Searching => Some(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(spinner("cover-search-spinner", 14., t.accent))
                .child(if found == 0 {
                    "Looking for releases with artwork…".to_owned()
                } else {
                    format!("{found} found so far, looking for more…")
                }),
        ),
        SearchState::Found if found > 0 => {
            Some(div().child(format!("{found} release{plural} found. Search complete.")))
        }
        SearchState::Stopped if search.downloading.is_none() => Some(div().child(format!(
            "Search stopped at {found} release{plural}; search again for more."
        ))),
        _ => None,
    }
    .map(|status| status.text_size(px(12.)).text_color(t.text_muted));

    let body = if !search.candidates.is_empty() {
        div()
            .flex()
            .flex_wrap()
            .gap_3()
            .children(
                search
                    .candidates
                    .iter()
                    .enumerate()
                    .map(|(index, candidate)| {
                        let action = match search.downloading {
                            Some(chosen) if chosen == index => CardAction::Downloading,
                            Some(_) => CardAction::Disabled,
                            None => {
                                let on_use = on_use.clone();
                                let chosen = candidate.clone();
                                CardAction::Use(Box::new(move |_, window, cx| {
                                    on_use(index, &chosen, window, cx);
                                }))
                            }
                        };
                        let error = search
                            .download_error
                            .as_ref()
                            .filter(|(failed, _)| *failed == index)
                            .map(|(_, error)| error.as_str());
                        candidate_card(index, candidate, action, error)
                    }),
            )
            .into_any_element()
    } else {
        match &search.state {
            SearchState::NotSearched | SearchState::Searching | SearchState::Stopped => {
                div().into_any_element()
            }
            SearchState::Failed(error) => div()
                .text_color(t.text_error)
                .child(error.clone())
                .into_any_element(),
            SearchState::Found => div()
                .text_color(t.text_muted)
                .child(format!("No release with artwork found for {query}."))
                .into_any_element(),
        }
    };

    div()
        .flex()
        .flex_col()
        .gap_3()
        .child(intro)
        .children(status)
        .child(body)
        .when(!search.candidates.is_empty(), |d| {
            if let SearchState::Failed(error) = &search.state {
                d.child(div().text_color(t.text_error).child(error.clone()))
            } else {
                d
            }
        })
        .child(
            div()
                .text_size(px(11.))
                .text_color(t.text_faint)
                .child("Release data from MusicBrainz. Artwork from the Cover Art Archive."),
        )
        .into_any_element()
}

/// What a candidate's "Use this cover" button shows.
enum CardAction {
    Use(OnClick),
    /// This candidate's cover is downloading.
    Downloading,
    /// Another candidate's cover is downloading.
    Disabled,
}

fn candidate_card(
    index: usize,
    candidate: &CoverCandidate,
    action: CardAction,
    error: Option<&str>,
) -> AnyElement {
    let t = theme();
    let button = match action {
        CardAction::Use(on_use) => link_button(
            ("cover-candidate-use", index),
            "Use this cover",
            Some(on_use),
        ),
        CardAction::Disabled => link_button(("cover-candidate-use", index), "Use this cover", None),
        CardAction::Downloading => div()
            .id(("cover-candidate-use", index))
            .flex_none()
            .h(px(22.))
            .px(px(6.))
            .flex()
            .items_center()
            .gap(px(6.))
            .text_size(px(12.))
            .text_color(t.text_secondary)
            .child(spinner(("cover-candidate-spinner", index), 12., t.accent))
            .child("Downloading cover…")
            .into_any_element(),
    };
    let details = [
        Some(candidate.artist_credit.clone()),
        candidate.date.clone(),
        candidate.country.clone(),
    ]
    .into_iter()
    .flatten()
    .filter(|part| !part.is_empty())
    .collect::<Vec<_>>()
    .join(" · ");
    let counts = match candidate.track_count {
        Some(count) => format!("{count} tracks · score {}", candidate.score),
        None => format!("score {}", candidate.score),
    };
    div()
        .w(px(320.))
        .flex()
        .gap_2()
        .child(
            div()
                .size(px(110.))
                .flex_none()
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
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(div().truncate().child(candidate.release_title.clone()))
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(t.text_muted)
                        .truncate()
                        .child(details),
                )
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(t.text_muted)
                        .child(counts),
                )
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(t.text_faint)
                        .truncate()
                        .child(format!("MBID {}", candidate.release_mbid)),
                )
                .child(div().pt_1().child(button))
                .children(error.map(|error| {
                    div()
                        .text_size(px(11.))
                        .text_color(t.text_error)
                        .child(format!("Download failed: {error}"))
                })),
        )
        .into_any_element()
}
