//! The Ranking section of the library window: a duel between two tracks,
//! and the tracks ranked by the Elo ratings the duels give.

use gpui::prelude::*;
use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    Bounds, Context, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ObjectFit, Pixels,
    SharedString, canvas, div, fill, list, point, px, rems, size,
};
use tape_app::{AppCommand, CatalogCommand, Duel, DuelOutcome, RANKING_ROWS, RankedTrackViewModel};
use tape_core::TrackId;

use crate::components::selectable_text::selectable_text;
use crate::components::ui::{
    artwork, h_flex, icon, mono, muted_text, picture_card, secondary_button, v_flex,
};
use crate::helpers::format_millis;
use crate::icons::Icon;
use crate::root::{Surface, TapeRoot};
use crate::theme::theme;

/// The width of the column the section is centered in.
const COLUMN: f32 = 440.;
/// The side of a duel's cover, and the width of its player.
const DUEL_COVER: f32 = 200.;
/// The height of a duel track's waveform, its loudest bar.
const WAVEFORM_HEIGHT: f32 = 36.;
/// The width of the time shown over the waveform.
const TIP_WIDTH: f32 = 40.;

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
    /// rows, then how many more there are. All in one column, centered.
    fn render_ranking_item(&self, item: usize, cx: &mut Context<Self>) -> gpui::AnyElement {
        let view = &self.ranking_view;
        let t = theme();
        let section = v_flex().w_full().max_w(px(COLUMN)).gap_2();
        let content = if item == 0 {
            if !view.loaded {
                section
                    .items_center()
                    .py_4()
                    .child(muted_text("ranking-loading", "Loading…"))
            } else {
                match &view.duel {
                    Some(duel) => section.child(self.render_duel(duel, cx)),
                    None => section.items_center().py_4().child(muted_text(
                        "duel-none",
                        "A duel needs at least two tracks in the library.",
                    )),
                }
            }
        } else if item == 1 {
            let totals = format!(
                "{} rated · {} {}",
                view.rated,
                view.duels,
                if view.duels == 1 { "duel" } else { "duels" }
            );
            section
                .pt_3()
                .border_t_1()
                .border_color(t.border_modal)
                .child(crate::components::sidebar_modal::section_title(
                    "Ranking",
                    Some(muted_text("ranking-totals", totals).into_any_element()),
                ))
                .when(view.ranking.is_empty(), |section| {
                    section.child(muted_text(
                        "ranking-empty",
                        "No track is rated yet: decide a duel to start the ranking.",
                    ))
                })
        } else {
            match view.ranking.get(item - 2) {
                Some(track) => section.child(self.render_ranking_row(item - 2, track, cx)),
                None => section.pt_2().pb_3().child(muted_text(
                    "ranking-more",
                    format!("The {RANKING_ROWS} best of {} rated tracks.", view.rated),
                )),
            }
        };
        h_flex()
            .w_full()
            .px(px(10.))
            // The list scrolls to the page's top edge: its first item keeps
            // the page's margin.
            .when(item == 0, |row| row.pt(px(18.)))
            .justify_center()
            .child(content)
            .into_any_element()
    }

    /// The question, the two tracks side by side, each chosen by a click on
    /// its card and listened to with the player under it, and the draw.
    fn render_duel(&self, duel: &Duel, cx: &mut Context<Self>) -> gpui::AnyElement {
        let t = theme();
        let side = |track: &RankedTrackViewModel, outcome: DuelOutcome, cx: &mut Context<Self>| {
            let chosen = duel.clone();
            let playing = track.preview.moving;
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
                });
            let caption = v_flex()
                .w_full()
                .pt(px(10.))
                .pb(px(6.))
                .items_center()
                .child(
                    div()
                        .max_w_full()
                        .truncate()
                        .text_size(rems(14. / 16.))
                        .line_height(px(19.))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(t.text_primary)
                        .child(track.title.clone()),
                )
                .child(
                    div()
                        .max_w_full()
                        .truncate()
                        .text_size(rems(13. / 16.))
                        .line_height(px(18.))
                        .text_color(t.text_secondary)
                        .child(track.artist.clone()),
                )
                .child(
                    mono(div())
                        .text_size(rems(11. / 16.))
                        .line_height(px(17.))
                        .text_color(t.text_faint)
                        .child(rating_label(track)),
                );
            let menu_track = track.clone();
            v_flex()
                .w(px(DUEL_COVER))
                .flex_none()
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                        this.open_ranked_track_context_menu(&menu_track, event, window, cx);
                    }),
                )
                .child(
                    picture_card(SharedString::from(format!("duel-{outcome:?}")), false)
                        .w(px(DUEL_COVER))
                        .child(cover)
                        .child(caption)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.decide_duel(&chosen, outcome);
                            this.surfaces.notify(Surface::Overlay, cx);
                        })),
                )
                .child(self.render_duel_player(track, outcome, cx))
        };
        let both = duel.clone();
        let key = |arrow: &'static str, what: &'static str| {
            h_flex()
                .gap(px(6.))
                .items_baseline()
                .child(
                    div()
                        .text_size(rems(14. / 16.))
                        .text_color(t.text_secondary)
                        .child(arrow),
                )
                .child(what)
        };
        v_flex()
            .w_full()
            .items_center()
            .pt(px(8.))
            .child(
                div()
                    .text_size(rems(15. / 16.))
                    .line_height(px(20.))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(t.text_primary)
                    .child("Which do you prefer?"),
            )
            .child(
                div()
                    .text_xs()
                    .line_height(px(18.))
                    .text_color(t.text_muted)
                    .child("Each choice moves both tracks in the ranking."),
            )
            .child(
                h_flex()
                    .w_full()
                    .mt(px(16.))
                    .items_start()
                    .justify_between()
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
            .child(
                v_flex()
                    .items_center()
                    .gap_2()
                    .mt(px(18.))
                    .mb(px(20.))
                    .child(secondary_button(
                        "duel-draw",
                        "Can't decide",
                        Some(Box::new(cx.listener(move |this, _, _, cx| {
                            this.decide_duel(&both, DuelOutcome::Draw);
                            this.surfaces.notify(Surface::Overlay, cx);
                        }))),
                    ))
                    .child(
                        h_flex()
                            .gap(px(24.))
                            .text_xs()
                            .text_color(t.text_faint)
                            .child(key("←", "left"))
                            .child(key("↓", "can't decide"))
                            .child(key("→", "right")),
                    ),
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

    /// Under a duel's card: its waveform, lit as far as its preview is, a
    /// press on it playing the track from there; then its play button
    /// between the time it is at and its length. Or why there is none.
    fn render_duel_player(
        &self,
        track: &RankedTrackViewModel,
        side: DuelOutcome,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let t = theme();
        if !track.local {
            return h_flex()
                .w_full()
                .h(px(WAVEFORM_HEIGHT))
                .mt(px(10.))
                .justify_center()
                .text_xs()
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
        let playing = track.preview.moving;
        let pointer = self.duel_pointer.filter(|pointer| pointer.side == side);
        let lit = if playing { t.accent } else { t.text_secondary };
        let unlit = gpui::Rgba {
            a: 0.45,
            ..t.text_faint
        };
        let waveform_data = track.waveform.clone();
        let hairline_color = t.text_primary;
        // Where the waveform was drawn, for the pointer to know where it is.
        let bounds = Rc::new(Cell::new(None::<Bounds<Pixels>>));
        let ratio_at = {
            let bounds = bounds.clone();
            move |x: Pixels| {
                bounds
                    .get()
                    .map(|bounds| ((x - bounds.origin.x) / bounds.size.width).clamp(0., 1.))
            }
        };
        let bars_canvas = {
            let bounds = bounds.clone();
            canvas(
                move |drawn, _, _| {
                    bounds.set(Some(drawn));
                    drawn
                },
                move |drawn, _, window, _| {
                    let count = waveform_data
                        .as_deref()
                        .map_or(tape_app::WAVEFORM_BARS, |data| data.len())
                        .max(1);
                    let bar_w = 2.0f32;
                    let width = drawn.size.width.as_f32();
                    let height = drawn.size.height.as_f32();
                    let step = if count > 1 {
                        (width - bar_w).max(0.) / (count - 1) as f32
                    } else {
                        0.
                    };
                    let center_y = drawn.origin.y.as_f32() + height * 0.5;
                    let count_f = count as f32;
                    let values = waveform_data.as_deref();
                    for index in 0..count {
                        let value = values.and_then(|v| v.get(index).copied()).unwrap_or(0);
                        let bar_h = (f32::from(value) / 255. * height).max(3.);
                        let x = drawn.origin.x.as_f32() + index as f32 * step;
                        let color = if (index as f32 + 0.5) / count_f <= ratio {
                            lit
                        } else {
                            unlit
                        };
                        let mut quad = fill(
                            Bounds::new(
                                point(px(x), px(center_y - bar_h * 0.5)),
                                size(px(bar_w), px(bar_h)),
                            ),
                            color,
                        );
                        quad.corner_radii = px(1.).into();
                        window.paint_quad(quad);
                    }
                    if let Some(pointer) = pointer {
                        let x = drawn.origin.x + px(pointer.ratio * width);
                        window.paint_quad(fill(
                            Bounds::new(
                                point(x, drawn.origin.y - px(2.)),
                                size(px(1.), drawn.size.height + px(4.)),
                            ),
                            hairline_color,
                        ));
                    }
                },
            )
            .size_full()
        };
        let id = track.id.clone();
        let waveform = div()
            .id(SharedString::from(format!("duel-waveform-{side:?}")))
            .relative()
            .w_full()
            .h(px(WAVEFORM_HEIGHT))
            .mt(px(10.))
            .cursor_pointer()
            .child(bars_canvas)
            .when_some(pointer, |waveform, pointer| {
                let x = pointer.ratio * DUEL_COVER;
                let time = (duration as f64 * f64::from(pointer.ratio)) as u64;
                waveform.child(
                    mono(div())
                        .absolute()
                        .top(px(-22.))
                        .left(px((x - TIP_WIDTH / 2.).clamp(0., DUEL_COVER - TIP_WIDTH)))
                        .w(px(TIP_WIDTH))
                        .py(px(1.))
                        .rounded_sm()
                        .bg(t.bg_muted)
                        .flex()
                        .justify_center()
                        .text_size(rems(11. / 16.))
                        .text_color(t.text_primary)
                        .child(format_millis(time)),
                )
            })
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                if !*hovered
                    && this
                        .duel_pointer
                        .is_some_and(|pointer| pointer.side == side)
                {
                    this.duel_pointer = None;
                    this.surfaces.notify(Surface::Overlay, cx);
                }
            }))
            .on_mouse_move({
                let ratio_at = ratio_at.clone();
                cx.listener(move |this, event: &MouseMoveEvent, _, cx| {
                    let Some(ratio) = ratio_at(event.position.x) else {
                        return;
                    };
                    let pressed = this
                        .duel_pointer
                        .filter(|pointer| pointer.side == side && event.dragging())
                        .and_then(|pointer| pointer.pressed);
                    let next = DuelPointer {
                        side,
                        ratio,
                        pressed,
                    };
                    if this.duel_pointer.is_some_and(|prev| {
                        prev.side == next.side
                            && prev.pressed == next.pressed
                            && (prev.ratio - next.ratio).abs() < 0.002
                    }) {
                        return;
                    }
                    this.duel_pointer = Some(next);
                    this.surfaces.notify(Surface::Overlay, cx);
                })
            })
            .on_mouse_down(MouseButton::Left, {
                let (ratio_at, id) = (ratio_at.clone(), id.clone());
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    let Some(ratio) = ratio_at(event.position.x) else {
                        return;
                    };
                    this.duel_pointer = Some(DuelPointer {
                        side,
                        ratio,
                        pressed: Some(ratio),
                    });
                    this.preview_duel_track(id.clone(), Some(ratio_ms(duration, ratio)));
                    this.surfaces.notify(Surface::Overlay, cx);
                })
            })
            // Dragged along it: plays from where it is let go.
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseUpEvent, _, cx| {
                    let Some(ratio) = ratio_at(event.position.x) else {
                        return;
                    };
                    let Some(pointer) = this.duel_pointer.as_mut() else {
                        return;
                    };
                    let pressed = pointer.pressed.take();
                    if pointer.side == side
                        && pressed.is_some_and(|pressed| (pressed - ratio).abs() > 0.01)
                    {
                        this.preview_duel_track(id.clone(), Some(ratio_ms(duration, ratio)));
                    }
                    this.surfaces.notify(Surface::Overlay, cx);
                }),
            );
        let id = track.id.clone();
        let play = div()
            .id(SharedString::from(format!("duel-play-{side:?}")))
            .size(px(30.))
            .flex_none()
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .border_1()
            .border_color(if playing { t.accent } else { t.border_modal })
            .bg(if playing { t.accent } else { t.bg_surface })
            .hover(|style| {
                style.bg(if playing {
                    t.accent_hover
                } else {
                    t.ghost_hover
                })
            })
            .child(icon(
                if playing {
                    Icon::PlayerPause
                } else {
                    Icon::PlayerPlay
                },
                12.,
                if playing { t.accent_on_fill } else { t.icon },
            ))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.preview_duel_track(id.clone(), None);
                this.surfaces.notify(Surface::Overlay, cx);
            }));
        let time = |text: String| {
            mono(div())
                .flex_1()
                .text_size(rems(11. / 16.))
                .text_color(if playing { t.text_muted } else { t.text_faint })
                .child(text)
        };
        v_flex()
            .w_full()
            .child(waveform)
            .child(
                h_flex()
                    .w_full()
                    .mt(px(6.))
                    .items_center()
                    .child(time(format_millis(at)))
                    .child(play)
                    .child(time(format_millis(duration)).flex().justify_end()),
            )
            .into_any_element()
    }
    /// One row of the ranking: its rank, the track, its rating and duels.
    fn render_ranking_row(
        &self,
        index: usize,
        track: &RankedTrackViewModel,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let t = theme();
        let menu_track = track.clone();
        h_flex()
            .w_full()
            .py(px(5.))
            .gap_2()
            .text_xs()
            .when(index > 0, |row| row.border_t_1().border_color(t.border))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    this.open_ranked_track_context_menu(&menu_track, event, window, cx);
                }),
            )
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
}

/// Where the pointer is over a duel track's waveform.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct DuelPointer {
    side: DuelOutcome,
    /// Its share of the waveform's width.
    ratio: f32,
    /// Where it was pressed, while it is dragged.
    pressed: Option<f32>,
}

/// The time `ratio` of the way through a track `duration` (ms) long.
fn ratio_ms(duration: u64, ratio: f32) -> u64 {
    (duration as f64 * f64::from(ratio)) as u64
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
