//! The Ranking section of the library window: a duel between two tracks,
//! and the tracks ranked by the Elo ratings the duels give.

use gpui::prelude::*;
use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    Bounds, Context, MouseButton, MouseDownEvent, ObjectFit, Pixels, SharedString, canvas, div,
    list, px, relative, rems,
};
use tape_app::{AppCommand, CatalogCommand, Duel, DuelOutcome, RANKING_ROWS, RankedTrackViewModel};
use tape_core::TrackId;

use crate::components::selectable_text::selectable_text;
use crate::components::ui::{
    artwork, card_caption, h_flex, icon, mono, muted_text, picture_card, secondary_button, v_flex,
};
use crate::helpers::format_millis;
use crate::icons::Icon;
use crate::root::TapeRoot;
use crate::theme::theme;

/// The side of a duel's cover.
const DUEL_COVER: f32 = 190.;

impl TapeRoot {
    /// Read a new duel and the ranking.
    pub(crate) fn request_ranking(&mut self) {
        self.dispatch(AppCommand::Catalog(CatalogCommand::ShowRanking));
    }

    fn decide_duel(&mut self, duel: &Duel, outcome: DuelOutcome) {
        self.dispatch(AppCommand::Catalog(CatalogCommand::DecideDuel {
            left: duel.left.id.clone(),
            right: duel.right.id.clone(),
            outcome,
        }));
    }

    /// Shows `view`. The section is a list, only its visible rows drawn:
    /// it keeps its scroll unless the rows changed in number.
    pub(crate) fn set_ranking_view(&mut self, view: tape_app::RankingViewModel) {
        self.ranking_view = view;
        let count = ranking_items(&self.ranking_view);
        let list = &self.ranking_list;
        if list.item_count() == count {
            list.remeasure_items(0..1);
        } else {
            let top = list.logical_scroll_top();
            list.reset(count);
            if top.item_ix < count {
                list.scroll_to(top);
            }
        }
    }

    pub(crate) fn render_ranking_section(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let root = cx.entity().downgrade();
        list(self.ranking_list.clone(), move |item, _window, cx| {
            root.update(cx, |this, cx| this.render_ranking_item(item, cx))
                .unwrap_or_else(|_| div().into_any_element())
        })
        .size_full()
        .into_any_element()
    }

    /// The items of the section's list: the duel, the ranking's title, its
    /// rows, then how many more there are.
    fn render_ranking_item(&self, item: usize, cx: &mut Context<Self>) -> gpui::AnyElement {
        let view = &self.ranking_view;
        let section = v_flex().px(px(10.)).gap_2();
        if item == 0 {
            let section = section.child(Self::modal_section_title("Duel", None));
            if !view.loaded {
                return section
                    .child(muted_text("ranking-loading", "Loading…"))
                    .into_any_element();
            }
            return match &view.duel {
                Some(duel) => section
                    .child(muted_text(
                        "duel-help",
                        "Which do you prefer? Each choice moves both tracks in the ranking.",
                    ))
                    .child(self.render_duel(duel, cx)),
                None => section.child(muted_text(
                    "duel-none",
                    "A duel needs at least two tracks in the library.",
                )),
            }
            .into_any_element();
        }
        if item == 1 {
            let totals = format!(
                "{} rated · {} {}",
                view.rated,
                view.duels,
                if view.duels == 1 { "duel" } else { "duels" }
            );
            return section
                .pt_2()
                .child(Self::modal_section_title(
                    "Ranking",
                    Some(muted_text("ranking-totals", totals).into_any_element()),
                ))
                .when(view.ranking.is_empty(), |section| {
                    section.child(muted_text(
                        "ranking-empty",
                        "No track is rated yet: decide a duel to start the ranking.",
                    ))
                })
                .into_any_element();
        }
        match view.ranking.get(item - 2) {
            Some(track) => section.child(ranking_row((item - 2, track))),
            None => section.pt_2().pb_1().child(muted_text(
                "ranking-more",
                format!("The {RANKING_ROWS} best of {} rated tracks.", view.rated),
            )),
        }
        .into_any_element()
    }

    /// The two tracks side by side, each chosen by a click on its card and
    /// listened to with the button on its cover, and the draw.
    fn render_duel(&self, duel: &Duel, cx: &mut Context<Self>) -> gpui::AnyElement {
        let t = theme();
        let side = |track: &RankedTrackViewModel, outcome: DuelOutcome, cx: &mut Context<Self>| {
            let chosen = duel.clone();
            let playing = track.preview.moving;
            let id = track.id.clone();
            let play = track.local.then(|| {
                div()
                    .id(SharedString::from(format!("duel-play-{outcome:?}")))
                    .absolute()
                    .left(px(8.))
                    .bottom(px(8.))
                    .size(px(34.))
                    .rounded_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .bg(if playing { t.accent } else { t.bg_panel })
                    .hover(|style| style.bg(if playing { t.accent_hover } else { t.bg_active }))
                    .child(icon(
                        if playing {
                            Icon::PlayerPause
                        } else {
                            Icon::PlayerPlay
                        },
                        14.,
                        if playing { t.accent_on_fill } else { t.icon },
                    ))
                    // Listening is not choosing: the card must not see the
                    // press either, or a release beside the button chooses.
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.preview_duel_track(id.clone(), None);
                        cx.notify();
                    }))
            });
            let cover = div()
                .relative()
                .size(px(DUEL_COVER))
                .child(artwork(track.artwork.as_ref(), ObjectFit::Cover, || {
                    div()
                        .size(px(DUEL_COVER))
                        .flex_none()
                        .rounded_sm()
                        .text_xl()
                }))
                .when(playing, |cover| {
                    cover.child(
                        div()
                            .absolute()
                            .inset_0()
                            .rounded_sm()
                            .border_2()
                            .border_color(t.accent),
                    )
                })
                .children(play);
            v_flex()
                .items_center()
                .gap_1()
                .child(
                    picture_card(SharedString::from(format!("duel-{outcome:?}")), false)
                        .w(px(DUEL_COVER))
                        .child(cover)
                        .child(card_caption(
                            track.title.clone(),
                            None,
                            track.artist.clone(),
                            Some(rating_label(track)),
                        ))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.decide_duel(&chosen, outcome);
                            cx.notify();
                        })),
                )
                .child(self.render_preview_progress(track, outcome, cx))
        };
        let both = duel.clone();
        v_flex()
            .items_center()
            .gap_3()
            .py(px(4.))
            .child(
                h_flex()
                    .items_start()
                    .gap_4()
                    .child(side(&duel.left, DuelOutcome::Left, cx))
                    .child(
                        div()
                            .h(px(DUEL_COVER))
                            .flex()
                            .items_center()
                            .text_size(rems(13. / 16.))
                            .text_color(t.text_faint)
                            .child("or"),
                    )
                    .child(side(&duel.right, DuelOutcome::Right, cx)),
            )
            .child(secondary_button(
                "duel-draw",
                "Can't decide",
                Some(Box::new(cx.listener(move |this, _, _, cx| {
                    this.decide_duel(&both, DuelOutcome::Draw);
                    cx.notify();
                }))),
            ))
            .child(
                mono(div())
                    .text_size(rems(11. / 16.))
                    .text_color(t.text_faint)
                    .child("← left · → right · ↓ can't decide · space listen"),
            )
            .into_any_element()
    }

    /// Play a track of the duel from `at` (ms), or from where it was left,
    /// or pause it if it plays.
    fn preview_duel_track(&mut self, track: TrackId, at: Option<u64>) {
        self.dispatch(AppCommand::Catalog(CatalogCommand::PreviewDuelTrack {
            track,
            at,
        }));
    }

    /// Stop listening to the duel's tracks: the user leaves the duel.
    pub(crate) fn stop_duel_preview(&mut self) {
        if self.ranking_view.duel.is_some() {
            self.dispatch(AppCommand::Catalog(CatalogCommand::StopDuelPreview));
        }
    }

    /// Whether a track of the duel is playing: what is shown moves.
    pub(crate) fn duel_preview_playing(&self) -> bool {
        self.ranking_view
            .duel
            .as_ref()
            .is_some_and(|duel| duel.left.preview.moving || duel.right.preview.moving)
    }

    /// The keys of the duel: arrows choose, space plays one track, then the
    /// other.
    pub(crate) fn duel_key(&mut self, key: &str) -> bool {
        let Some(duel) = self.ranking_view.duel.clone() else {
            return false;
        };
        match key {
            "left" => self.decide_duel(&duel, DuelOutcome::Left),
            "right" => self.decide_duel(&duel, DuelOutcome::Right),
            "down" => self.decide_duel(&duel, DuelOutcome::Draw),
            "space" => {
                let next = if duel.left.preview.moving && duel.right.local {
                    &duel.right
                } else if duel.left.local {
                    &duel.left
                } else {
                    &duel.right
                };
                self.preview_duel_track(next.id.clone(), None);
            }
            _ => return false,
        }
        true
    }

    /// Under a duel's card: how far its preview is, a click on the bar
    /// playing it from there, or why there is none.
    fn render_preview_progress(
        &self,
        track: &RankedTrackViewModel,
        side: DuelOutcome,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let t = theme();
        if !track.local {
            return div()
                .w(px(DUEL_COVER))
                .text_size(rems(11. / 16.))
                .text_color(t.text_faint)
                .child("Not on this device")
                .into_any_element();
        }
        let duration = track.duration_ms;
        let at = track.preview.now().min(duration);
        let ratio = if duration == 0 {
            0.
        } else {
            at as f32 / duration as f32
        };
        // Where the bar was drawn, for the click to know where it fell.
        let bounds = Rc::new(Cell::new(None::<Bounds<Pixels>>));
        let group = SharedString::from(format!("duel-bar-{side:?}"));
        let id = track.id.clone();
        let bar = h_flex()
            .id(group.clone())
            .group(group.clone())
            .w_full()
            .h(px(12.))
            .cursor_pointer()
            .child(
                div()
                    .w_full()
                    .h(px(3.))
                    .group_hover(group, |bar| bar.h(px(5.)))
                    .rounded_full()
                    .bg(t.border_modal)
                    .child(
                        div()
                            .h_full()
                            .w(relative(ratio))
                            .rounded_full()
                            .bg(t.accent),
                    ),
            )
            .child({
                let bounds = bounds.clone();
                canvas(move |drawn, _, _| bounds.set(Some(drawn)), |_, _, _, _| {})
                    .absolute()
                    .size_full()
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    let Some(bounds) = bounds.get() else {
                        return;
                    };
                    let ratio =
                        ((event.position.x - bounds.origin.x) / bounds.size.width).clamp(0., 1.);
                    let at = (duration as f64 * f64::from(ratio)) as u64;
                    this.preview_duel_track(id.clone(), Some(at));
                    cx.notify();
                }),
            );
        v_flex()
            .w(px(DUEL_COVER))
            .child(bar)
            .child(
                mono(div())
                    .whitespace_nowrap()
                    .text_size(rems(11. / 16.))
                    .text_color(if track.preview.moving {
                        t.text_muted
                    } else {
                        t.text_faint
                    })
                    .child(format!(
                        "{} / {}",
                        format_millis(at),
                        format_millis(duration)
                    )),
            )
            .into_any_element()
    }
}

/// The duel, then the ranking's title, its rows and the note of the others.
fn ranking_items(view: &tape_app::RankingViewModel) -> usize {
    if !view.loaded {
        return 1;
    }
    2 + view.ranking.len() + usize::from(view.rated > u64::from(RANKING_ROWS))
}

/// What a duel's card says of its track's rating.
fn rating_label(track: &RankedTrackViewModel) -> String {
    match track.rating {
        Some(rating) => format!("{rating} · {}", duels_text(track.duels)),
        None => "unrated".to_owned(),
    }
}

fn duels_text(duels: u32) -> String {
    format!("{duels} {}", if duels == 1 { "duel" } else { "duels" })
}

/// One row of the ranking: its rank, the track, its rating and duels.
fn ranking_row((index, track): (usize, &RankedTrackViewModel)) -> gpui::AnyElement {
    let t = theme();
    h_flex()
        .w_full()
        .py(px(5.))
        .gap_2()
        .text_xs()
        .when(index > 0, |row| row.border_t_1().border_color(t.border))
        .child(
            mono(div())
                .w(px(28.))
                .flex_none()
                .text_color(t.text_faint)
                .child(format!("{}", index + 1)),
        )
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .truncate()
                        .text_color(t.text_primary)
                        .child(selectable_text(
                            ("ranking-title", index),
                            track.title.clone(),
                        )),
                )
                .child(
                    div()
                        .truncate()
                        .text_color(t.text_muted)
                        .child(selectable_text(
                            ("ranking-artist", index),
                            track.artist.clone(),
                        )),
                ),
        )
        .child(
            mono(div())
                .flex_none()
                .text_color(t.text_faint)
                .child(duels_text(track.duels)),
        )
        .child(
            mono(div())
                .w(px(40.))
                .flex_none()
                .flex()
                .justify_end()
                .text_color(t.text_primary)
                .child(
                    track
                        .rating
                        .map_or_else(String::new, |rating| rating.to_string()),
                ),
        )
        .into_any_element()
}
