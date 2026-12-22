use gpui::prelude::*;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    ClickEvent, Context, Focusable, Pixels, Point, ScrollEvent, Window, div, ease_in_out, px, rems,
};

use tape_app::{
    AppCommand, CatalogViewModel, DownloadScope, Order, Page, TagCommand, TagViewModel,
    TracksViewModel, clicked_sort,
};
use tape_core::{TrackSort, TrackSortOrder};

use crate::components::detail_header::{IMAGE_SIZE, more_button};
use crate::components::home::empty_picture;
use crate::components::rail::{HIT_WIDTH, catalog_gutters};
use crate::components::sort_header::{
    SortMark, TrackColumnsForFrame, sort_header_cell, sort_mark, track_sort_header,
};
use crate::components::tooltip::Tooltip;
use crate::components::ui::{
    Key, OnClick, StripForm, artwork_img, ghost_icon_button, h_flex, icon, key_strip, mono, v_flex,
};
use crate::icons::Icon;
use crate::root::scroll::ScrollAnchor;
use crate::root::tags::{DESCRIPTION_LIMIT, collapsed};
use crate::root::{Surface, TapeRoot};
use crate::theme::theme;

/// How long a tag's header takes to fold or open.
const FOLD_DURATION: Duration = Duration::from_millis(360);
/// The folded header's height.
const FOLDED_HEIGHT: f32 = 48.;

/// The tag header at the last render, including any fold or opening in progress.
#[derive(Clone, Copy)]
pub(crate) struct HeaderFold {
    /// A hash of the tags listed: another listing's header shows with it.
    tags: u64,
    folded: bool,
    started: Option<Instant>,
}

/// Computes whether the tag header should be folded on this render.
///
/// Folding triggers when scrolling down past the top; once folded, the header
/// stays folded (even if shrinking it makes all rows fit on screen) until an
/// upward scroll at the top maximizes it, or a header field is edited.
fn next_folded(
    same_tags_folded: Option<bool>,
    is_tracks: bool,
    editing: bool,
    scrolled_past_top: bool,
) -> bool {
    if !is_tracks || editing {
        return false;
    }
    match same_tags_folded {
        Some(true) => true,
        Some(false) | None => scrolled_past_top,
    }
}

/// Whether an upward scroll event while already at the top should maximize a
/// minimized tag header.
fn should_maximize_on_scroll_up(folded: bool, delta: Point<Pixels>, at_top: bool) -> bool {
    folded && at_top && delta.y > px(0.) && delta.y > delta.x.abs()
}

impl TapeRoot {
    /// A compact library header or an album-style tag header above the sort row.
    pub(crate) fn render_content_header(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui::AnyElement> {
        let Some(listing) = self.catalog_view.listing() else {
            // No tag's header shows: the next one shows with its view.
            self.tag_header_fold.set(None);
            return None;
        };
        let totals = listing.totals;
        let selected = self.listed_tags();
        let title = match selected {
            None => "All music".to_owned(),
            Some([]) => "Untagged".to_owned(),
            Some(selected) => self
                .tags_view
                .tags
                .iter()
                .filter(|tag| selected.contains(&tag.id))
                .map(|tag| tag.name.as_str())
                .collect::<Vec<_>>()
                .join(" & "),
        };
        let t = theme();
        let tag = selected
            .filter(|selected| selected.len() == 1)
            .and_then(|selected| self.tags_view.tags.iter().find(|tag| tag.id == selected[0]));
        // Inside the gutters, padded as the sort row under it, with no line
        // between them.
        let heading = |large| {
            div()
                .min_w_0()
                .truncate()
                .when(large, |title| title.text_2xl())
                .when(!large, |title| title.text_size(rems(15. / 16.)))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(t.text_primary)
                .child(title.clone())
        };
        let row = || h_flex().w_full().flex_none().px(px(12.));
        let play = |cx: &mut Context<Self>| {
            let enabled = if self.remote.device.is_some() {
                self.remote.connected
                    && tag
                        .and_then(|t| self.remote_tag_count(&t.id))
                        .is_none_or(|n| n > 0)
            } else {
                totals.downloaded_bytes > 0
            };
            h_flex()
                .flex_none()
                .gap_2()
                .child(self.render_play_buttons("content-play", enabled, None, cx))
                .children(tag.cloned().map(|tag| {
                    more_button(
                        "tag-more",
                        cx.listener(move |this, event: &ClickEvent, window, cx| {
                            this.open_tag_menu(tag.clone(), event.position(), window, cx);
                        }),
                    )
                }))
                .into_any_element()
        };
        let compact_row = |folded, cx: &mut Context<Self>| {
            row()
                .h(px(if folded { FOLDED_HEIGHT } else { 40. }))
                .gap_3()
                .when(folded, |row| {
                    row.children(tag.map(|tag| self.render_tag_thumbnail(tag)))
                })
                .child(heading(false))
                .children(self.render_listing_summary())
                .when(folded, |row| {
                    row.children(tag.and_then(|tag| self.render_tag_status(tag)))
                })
                .child(div().flex_1())
                .child(play(cx))
        };
        let open_row = |cx: &mut Context<Self>| {
            let row = row().py(px(12.)).gap_4();
            let play = play(cx);
            if let Some((tag, header)) = tag.zip(self.tag_header.as_ref()) {
                let size = self.tag_artwork_size(window);
                row.child(self.render_tag_artwork(tag, size, cx))
                    .child(self.render_tag_header_edit(tag, header, play, window, cx))
            } else {
                row.child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_2()
                        .child(heading(true))
                        .children(self.render_listing_summary())
                        .children(tag.and_then(|tag| self.render_tag_files(tag, cx)))
                        .child(play),
                )
            }
        };
        let measured_open_row = |cx: &mut Context<Self>| {
            let root = cx.entity();
            div()
                .on_children_prepainted(move |bounds, _, cx| {
                    root.read(cx)
                        .tag_header_open_height
                        .set(bounds[0].size.height.as_f32());
                })
                .id("tag-header-open")
                .w_full()
                .child(open_row(cx))
        };
        let folded_row = |cx: &mut Context<Self>| {
            div()
                .id("tag-header-folded")
                .w_full()
                .child(compact_row(true, cx))
        };
        let is_tracks = matches!(self.catalog_view, CatalogViewModel::Tracks(_));
        let editing = self.tag_header_editing(window, cx);
        let scrolled_past_top = self.tracks_scrolled_past_top();
        // A fold or an opening animates; a header that shows with its view
        // (another tag's included) does not.
        let fold = selected.map(|selected| {
            let tags = {
                let mut hasher = DefaultHasher::new();
                selected.hash(&mut hasher);
                hasher.finish()
            };
            let same_tags = self.tag_header_fold.get().filter(|last| last.tags == tags);
            let folded = next_folded(
                same_tags.map(|last| last.folded),
                is_tracks,
                editing,
                scrolled_past_top,
            );
            HeaderFold {
                tags,
                folded,
                started: match same_tags {
                    Some(last) if !cx.reduce_motion() => {
                        if last.folded != folded {
                            Some(Instant::now())
                        } else {
                            last.started.filter(|start| start.elapsed() < FOLD_DURATION)
                        }
                    }
                    Some(_) => None,
                    None => {
                        self.tag_header_open_height.set(FOLDED_HEIGHT);
                        None
                    }
                },
            }
        });
        let folded = fold.is_some_and(|fold| fold.folded);
        self.tag_header_fold.set(fold);
        let row = if let Some(start) = fold.and_then(|fold| fold.started) {
            window.request_animation_frame();
            let progress =
                ease_in_out((start.elapsed().as_secs_f32() / FOLD_DURATION.as_secs_f32()).min(1.));
            let compactness = if folded { progress } else { 1. - progress };
            let open_height = self.tag_header_open_height.get();
            let height = open_height + (FOLDED_HEIGHT - open_height) * compactness;
            let open_opacity = (1. - 2. * compactness).max(0.);
            let folded_opacity = (2. * compactness - 1.).max(0.);
            div()
                .relative()
                .w_full()
                .h(px(height))
                .overflow_hidden()
                .child(
                    measured_open_row(cx)
                        .absolute()
                        .top_0()
                        .left_0()
                        .opacity(open_opacity)
                        .when(open_opacity == 0., |row| row.hidden()),
                )
                .child(
                    folded_row(cx)
                        .absolute()
                        .top_0()
                        .left_0()
                        .opacity(folded_opacity)
                        .when(folded_opacity == 0., |row| row.hidden()),
                )
                .into_any_element()
        } else if selected.is_none() {
            compact_row(false, cx).into_any_element()
        } else if folded {
            folded_row(cx).into_any_element()
        } else {
            measured_open_row(cx).into_any_element()
        };
        Some(
            catalog_gutters(div().w_full().flex_none())
                .child(row)
                .into_any_element(),
        )
    }

    /// Maximizes a minimized tag header when scrolling up while already at the
    /// top of the track list (including when all tracks fit on screen).
    pub(crate) fn handle_catalog_scroll(
        &mut self,
        event: &ScrollEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_side_panel_full_view()
            || !matches!(self.catalog_view, CatalogViewModel::Tracks(_))
            || self.listed_tags().is_none()
        {
            return;
        }
        let Some(mut fold) = self.tag_header_fold.get() else {
            return;
        };
        let delta = event.delta.pixel_delta(window.line_height());
        if should_maximize_on_scroll_up(fold.folded, delta, self.scroll.tracks.is_at_top()) {
            fold.folded = false;
            fold.started = (!cx.reduce_motion()).then(Instant::now);
            self.tag_header_fold.set(Some(fold));
            self.scroll.tracks.jump_to(ScrollAnchor::Top(px(0.)));
            self.surfaces.notify(Surface::Catalog, cx);
        }
    }

    /// Whether either of the tag header's editable fields currently has focus.
    fn tag_header_editing(&self, window: &Window, cx: &Context<Self>) -> bool {
        self.tag_header.as_ref().is_some_and(|header| {
            header.name.read(cx).focus_handle(cx).is_focused(window)
                || header
                    .description
                    .read(cx)
                    .focus_handle(cx)
                    .is_focused(window)
        })
    }

    /// Whether the tracks under a tag's header are scrolled past their top.
    fn tracks_scrolled_past_top(&self) -> bool {
        const OPEN_WITHIN: f32 = 8.;
        if !matches!(self.catalog_view, CatalogViewModel::Tracks(_)) {
            return false;
        }
        match self.scroll.tracks.current_anchor() {
            ScrollAnchor::Top(y) => y > px(OPEN_WITHIN),
            ScrollAnchor::Item { .. } => true,
        }
    }

    /// Whether this device's automatic downloads keep `tag`'s tracks.
    fn keeps_tag(&self, tag: &TagViewModel) -> bool {
        self.settings
            .auto_downloads
            .get(&self.library_info_view.library_id)
            .is_some_and(|choice| choice.keeps_tag(&tag.id))
    }

    /// A tag's files on this computer, in its open header: how many are
    /// here, downloading or removing them, and whether automatic downloads
    /// keep them. Nothing while a remote player is chosen: the summary says
    /// how many it has.
    fn render_tag_files(
        &self,
        tag: &TagViewModel,
        cx: &mut Context<Self>,
    ) -> Option<gpui::AnyElement> {
        if self.remote_player_name().is_some() {
            return None;
        }
        let t = theme();
        let files = self.render_collection_files(
            "tag-files",
            DownloadScope::Tags(vec![tag.id.clone()]),
            format!("\"{}\"", tag.name),
            &tag.files,
            cx,
        );
        let kept = self.keeps_tag(tag).then(|| {
            h_flex()
                .id("tag-kept")
                .flex_none()
                .gap_1()
                .text_xs()
                .text_color(t.accent)
                .tooltip(Tooltip::builder(
                    "Its tracks download to this computer automatically".into(),
                    Vec::new(),
                ))
                .child(icon(Icon::TrayDown, 12., t.accent))
                .child("Kept")
        });
        if files.is_none() && kept.is_none() {
            return None;
        }
        Some(
            h_flex()
                .flex_wrap()
                .gap_x_3()
                .gap_y_1()
                .children(files)
                .children(kept)
                .into_any_element(),
        )
    }

    /// A tag's files on this computer, in its folded header: only how many
    /// are here, with a mark when automatic downloads keep them.
    fn render_tag_status(&self, tag: &TagViewModel) -> Option<gpui::AnyElement> {
        if self.remote_player_name().is_some() {
            return None;
        }
        let t = theme();
        let status = self.render_collection_status(
            "tag-files-folded",
            &DownloadScope::Tags(vec![tag.id.clone()]),
            &tag.files,
        );
        let kept = self
            .keeps_tag(tag)
            .then(|| icon(Icon::TrayDown, 12., t.accent));
        if status.is_none() && kept.is_none() {
            return None;
        }
        Some(
            h_flex()
                .flex_none()
                .gap_2()
                .children(status)
                .children(kept)
                .into_any_element(),
        )
    }

    /// The tag's picture in the minimized header: small, and not editable.
    fn render_tag_thumbnail(&self, tag: &tape_app::TagViewModel) -> gpui::AnyElement {
        let t = theme();
        let picture = match &tag.artwork {
            Some(cover) => artwork_img(cover, |image| image.object_fit(gpui::ObjectFit::Cover)),
            None => empty_picture(
                div().size_full(),
                mono(div())
                    .text_color(t.text_faint)
                    .child("#")
                    .into_any_element(),
            ),
        };
        div()
            .flex_none()
            .size(px(32.))
            .rounded_sm()
            .overflow_hidden()
            .child(picture)
            .into_any_element()
    }

    fn tag_artwork_size(&self, window: &Window) -> f32 {
        let width = self.catalog_width(window) - self.side_panel_width(window).unwrap_or(px(0.));
        // Leave room for the pinned header's controls and for the tracks below it.
        IMAGE_SIZE
            .min((width.as_f32() - 250.).max(96.))
            .min((window.viewport_size().height.as_f32() - 520.).max(96.))
    }

    fn render_tag_artwork(
        &self,
        tag: &tape_app::TagViewModel,
        size: f32,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let t = theme();
        let tag_id = tag.id.clone();
        let random_id = tag.id.clone();
        let picture = match &tag.artwork {
            Some(cover) => artwork_img(cover, |image| image.object_fit(gpui::ObjectFit::Cover)),
            None => empty_picture(
                div().size_full(),
                mono(div())
                    .text_xl()
                    .text_color(t.text_faint)
                    .child("#")
                    .into_any_element(),
            ),
        };
        div()
            .id("tag-header-image")
            .group("tag-header-image")
            .relative()
            .flex_none()
            .size(px(size))
            .rounded_lg()
            .overflow_hidden()
            .cursor_pointer()
            .tooltip(Tooltip::builder("Change image".into(), Vec::new()))
            .child(picture)
            .child(
                div()
                    .id("tag-header-image-random")
                    .absolute()
                    // Inset: a button against the picture's edges looks cut.
                    .top(px(6.))
                    .right(px(6.))
                    .rounded_md()
                    .bg(t.bg_surface)
                    .invisible()
                    .group_hover("tag-header-image", |style| style.visible())
                    .tooltip(Tooltip::builder("New random image".into(), Vec::new()))
                    .child(ghost_icon_button(
                        "tag-header-image-new",
                        Icon::Shuffle,
                        cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.dispatch(AppCommand::Tags(TagCommand::SetImage {
                                tag_id: random_id.clone(),
                                image: None,
                            }));
                        }),
                    )),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                let tag_id = tag_id.clone();
                this.choose_image(cx, move |this, path, _| {
                    this.dispatch(AppCommand::Tags(TagCommand::SetImage {
                        tag_id,
                        image: Some(path),
                    }));
                });
            }))
            .into_any_element()
    }

    /// The editable title and description beside the tag artwork.
    fn render_tag_header_edit(
        &self,
        tag: &TagViewModel,
        header: &crate::root::tags::TagHeader,
        play: gpui::AnyElement,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let t = theme();
        let count = collapsed(header.description.read(cx).text())
            .chars()
            .count();
        let description_focused = header
            .description
            .read(cx)
            .focus_handle(cx)
            .is_focused(window);
        let description = if description_focused {
            h_flex()
                .flex_1()
                .min_w_0()
                .gap_2()
                .child(div().flex_1().min_w_0().child(header.description.clone()))
                .child(
                    mono(div())
                        .flex_none()
                        .text_size(rems(11. / 16.))
                        .text_color(if count > DESCRIPTION_LIMIT {
                            t.text_error
                        } else {
                            t.text_muted
                        })
                        .child(format!("{count} / {DESCRIPTION_LIMIT}")),
                )
                .into_any_element()
        } else {
            let text = header.description.read(cx).text().to_owned();
            let focus = header.description.read(cx).focus_handle(cx);
            div()
                .id("tag-header-description")
                .flex_1()
                .min_w_0()
                .truncate()
                .px(px(8.))
                .py(px(4.))
                .border_1()
                .border_color(gpui::transparent_black())
                .rounded_sm()
                .cursor_text()
                .hover(|style| style.bg(t.bg_input).border_color(t.border_input))
                .text_sm()
                .map(|text_div| {
                    if text.is_empty() {
                        text_div.text_color(t.text_faint).child("Add a description")
                    } else {
                        text_div.text_color(t.text_faint).child(text)
                    }
                })
                .on_click(move |_, window, cx| focus.focus(window, cx))
                .into_any_element()
        };
        v_flex()
            .key_context("TapeTagHeader")
            .on_action(cx.listener(Self::save_tag_header))
            .on_action(cx.listener(Self::cancel_tag_header))
            .flex_1()
            .min_w_0()
            .gap_2()
            .child(
                h_flex()
                    .max_w(px(420.))
                    .gap_2()
                    .child(
                        mono(div())
                            .flex_none()
                            .text_2xl()
                            .text_color(t.text_faint)
                            .child("#"),
                    )
                    .child(div().flex_1().min_w_0().child(header.name.clone())),
            )
            .children(self.render_listing_summary())
            .children(self.render_tag_files(tag, cx))
            .child(div().max_w(px(480.)).child(description))
            .child(play)
            .into_any_element()
    }

    /// The size of what is listed, in the header row: "185 albums · 141 h ·
    /// 32.7 GB".
    fn render_listing_summary(&self) -> Option<gpui::AnyElement> {
        let parts = self.listing_summary()?;
        Some(
            mono(div())
                .flex_none()
                .text_size(rems(11. / 16.))
                .text_color(theme().text_faint)
                .child(parts.join(" · "))
                .into_any_element(),
        )
    }

    pub(crate) fn render_sort_header(
        &self,
        data: &TracksViewModel,
        columns: Rc<TrackColumnsForFrame>,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let sort = data.sort;
        let version = data.window.metadata.version;
        // A column of the sort: its click builds the sort it asks for.
        let column = |index: usize, key: TrackSort| {
            let next = clicked_sort(&sort, key);
            sort_header_cell(
                ("sort", index),
                track_sort_label(key),
                sort_mark(&sort, key),
                cx.listener(move |this, _, _, cx| {
                    this.update_sort(version, next);
                    cx.notify();
                }),
            )
            .w_full()
            .truncate()
            .into_any_element()
        };

        // A tag's own order is available for a selection of one tag. It has
        // no direction, and a click while it sorts first changes nothing.
        let leading = self
            .listed_tags()
            .is_some_and(|tags| tags.len() == 1)
            .then(|| {
                let mark = sort_mark(&sort, TrackSort::TagOrder).map(|mark| SortMark {
                    ascending: None,
                    ..mark
                });
                let first = mark.is_some_and(|mark| mark.rank == 1);
                sort_header_cell(
                    "sort-tag-order",
                    "#",
                    mark,
                    cx.listener(move |this, _, _, cx| {
                        if !first {
                            this.update_sort(
                                version,
                                TrackSortOrder::new(TrackSort::TagOrder, true),
                            );
                            cx.notify();
                        }
                    }),
                )
                .into_any_element()
            });
        let visible = self.settings.columns;
        let text = [
            Some(column(0, TrackSort::Title)),
            visible.album.then(|| column(1, TrackSort::Album)),
            visible.artist.then(|| column(2, TrackSort::Artist)),
            visible
                .year
                .then(|| column(3, TrackSort::year_column(&sort))),
            visible.number.then(|| column(4, TrackSort::TrackNumber)),
            visible.listens.then(|| column(5, TrackSort::Listens)),
            visible.elo.then(|| column(6, TrackSort::Elo)),
            visible.size.then(|| column(7, TrackSort::Size)),
            visible.duration.then(|| column(8, TrackSort::Duration)),
        ];
        track_sort_header(columns, HIT_WIDTH, leading, text).into_any_element()
    }

    /// The Play and Shuffle buttons of the view shown, for a place that has
    /// the unique `id_prefix`; both disabled unless `enabled`.
    pub(crate) fn render_play_buttons(
        &self,
        id_prefix: &'static str,
        enabled: bool,
        panel_page: Option<&Page>,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let version = self.catalog_view.version();
        key_strip(
            StripForm::Bordered,
            [
                (false, Icon::PlayerPlay, "Play"),
                (true, Icon::Shuffle, "Shuffle"),
            ]
            .map(|(random, icon, label)| {
                let panel_page = panel_page.cloned();
                let key = Key::new(
                    (id_prefix, random as usize),
                    enabled.then(|| -> OnClick {
                        Box::new(cx.listener(move |this, _, _, cx| {
                            let order = if random {
                                Order::Random
                            } else {
                                Order::Canonic
                            };
                            this.play(order, panel_page.as_ref(), version);
                            cx.notify();
                        }))
                    }),
                )
                .icon(icon)
                .label(label)
                .grow();
                if random { key } else { key.primary() }
            }),
        )
        // Two keys of the same width.
        .w(px(172.))
        .into_any_element()
    }
}

fn track_sort_label(key: TrackSort) -> &'static str {
    match key {
        TrackSort::TagOrder => "Order",
        TrackSort::Title => "Title",
        TrackSort::Album => "Album",
        TrackSort::Year => "Year",
        TrackSort::AlbumYear => "Album year",
        TrackSort::Artist => "Artist",
        TrackSort::TrackNumber => "#",
        TrackSort::Listens => "Listens",
        TrackSort::Elo => "Elo",
        TrackSort::Size => "Size",
        TrackSort::Duration => "Duration",
    }
}

#[cfg(test)]
mod tests {
    use gpui::point;

    use super::*;

    #[test]
    fn tag_header_folds_on_scroll_down_and_stays_folded_until_explicitly_maximized() {
        // First render at top -> open; first render restored scrolled down -> folded.
        assert!(!next_folded(None, true, false, false));
        assert!(next_folded(None, true, false, true));

        // Open header folds when scrolled past top, unless editing.
        assert!(next_folded(Some(false), true, false, true));
        assert!(!next_folded(Some(false), true, true, true));

        // Once folded, it stays folded even if the list is now at the top
        // (e.g. small tag where everything fits once minimized).
        assert!(next_folded(Some(true), true, false, false));
        assert!(next_folded(Some(true), true, false, true));

        // Leaving tracks or focusing an editable field opens it.
        assert!(!next_folded(Some(true), false, false, false));
        assert!(!next_folded(Some(true), true, true, false));
    }

    #[test]
    fn tag_header_maximizes_only_when_scrolling_up_at_the_top() {
        let up = point(px(0.), px(12.));
        let down = point(px(0.), px(-12.));
        let sideways = point(px(20.), px(4.));

        assert!(should_maximize_on_scroll_up(true, up, true));
        // Not folded, not at top, scrolling down, or mostly horizontal -> no maximize.
        assert!(!should_maximize_on_scroll_up(false, up, true));
        assert!(!should_maximize_on_scroll_up(true, up, false));
        assert!(!should_maximize_on_scroll_up(true, down, true));
        assert!(!should_maximize_on_scroll_up(true, sideways, true));
    }
}
